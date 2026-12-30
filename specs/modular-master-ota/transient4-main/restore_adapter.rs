// Dedicated new-main restoration lab. No normal modules or outputs run
// until exact protected archive readback and signed Complete receipt.
fn restore_receipt_ready() -> Result<bool, Err> {
    let parts = Parts::discover()?;
    let (a, j) = restore_record(&parts)?;
    Ok(j.phase() == crab_update::recovery::Phase::Complete
        && read_local()?.is_some_and(|r| r.checkpoint.anchor == a))
}
fn retire_old_recovery(
    parts: &Parts,
    j: &Journal,
    plan: &Plan,
    target: Target,
    obs: MainObservation,
) -> Result<Proof<Evidence>, Err> {
    let intent =
        lease_guard::InvalidateHeader::authorize(j, plan, target, obs).map_err(|_| Err::Denied)?;
    parts.current_main()?;
    if intent.erase_range() != (parts.all[3].address()..parts.all[3].address() + SECTOR as u32) {
        return Err(Err::Bounds);
    }
    let mut records = [s::esp_ota_select_entry_t {
        ota_seq: 0,
        seq_label: [0; 20],
        ota_state: 0,
        crc: 0,
    }; 2];
    for (i, r) in records.iter_mut().enumerate() {
        let mut raw = [0; 32];
        parts.all[4].read(i * SECTOR, &mut raw, 0)?;
        r.ota_seq = u32::from_le_bytes(raw[..4].try_into().unwrap());
        r.seq_label.copy_from_slice(&raw[4..24]);
        r.ota_state = u32::from_le_bytes(raw[24..28].try_into().unwrap());
        r.crc = u32::from_le_bytes(raw[28..32].try_into().unwrap());
    }
    let active =
        usize::try_from(unsafe { s::bootloader_common_get_active_otadata(records.as_mut_ptr()) })
            .map_err(|_| Err::State)?;
    if active > 1
        || records[active].ota_seq == 0
        || (records[active].ota_seq - 1) % 2 != 0
        || records[active].ota_state != s::esp_ota_img_states_t_ESP_OTA_IMG_VALID
    {
        return Err(Err::State);
    }
    parts.all[3].erase(0, SECTOR, 0)?;
    // Never erase the CRC-valid active main OTA selection. Retire only the
    // inactive record (even if already erased); verify actual SDK selection.
    parts.all[4].erase((1 - active) * SECTOR, SECTOR, 0)?;
    parts.current_main()?;
    let mut state = 0;
    let rc = unsafe { s::esp_ota_get_state_partition(parts.all[3].0, &mut state) };
    if rc != s::ESP_ERR_NOT_FOUND || unsafe { s::esp_ota_check_rollback_is_possible() } {
        return Err(Err::State);
    }
    let mut after = obs;
    after.sha256 = parts.main_hash(plan.main_image().bytes as usize)?;
    intent
        .finish(j, plan, target, after, &parts.header()?)
        .map_err(|_| Err::Denied)
}
#[derive(Clone)]
struct RestorePermit(Rc<RuntimePermit>);
impl Authority for RestorePermit {
    fn allows(&self, stamp: Stamp, address: Address, len: usize, access: Access) -> bool {
        access != Access::MapXip && self.0.allows(stamp, address, len, access)
    }
}
struct RestoreNor {
    part: Part,
    region: Region,
    permit: RestorePermit,
}
impl RestoreNor {
    fn min(&self) -> usize {
        if self.region == Region::Leased {
            SECTOR
        } else {
            0
        }
    }
    fn allowed(&self, at: usize, n: usize, access: Access) -> bool {
        self.permit.allows(
            self.permit.0.stamp,
            Address {
                region: self.region,
                offset: at,
            },
            n,
            access,
        )
    }
}
impl Flash for RestoreNor {
    fn size(&self) -> usize {
        self.part.size()
    }
    fn read(&self, at: usize, buf: &mut [u8]) -> bool {
        self.allowed(at, buf.len(), Access::Read) && self.part.read(at, buf, self.min()).is_ok()
    }
    fn write(&mut self, at: usize, b: &[u8]) -> bool {
        self.allowed(at, b.len(), Access::Write) && self.part.write(at, b, self.min()).is_ok()
    }
    fn erase(&mut self, at: usize, n: usize) -> bool {
        self.allowed(at, n, Access::Erase) && self.part.erase(at, n, self.min()).is_ok()
    }
}
struct RoutedDownload(crab_update::archive_wire::Download<crate::transient_tls_probe::SdkTls>);
impl crab_master_rs::storage::extents::archive::Source for RoutedDownload {
    fn read_exact(&mut self, b: &mut [u8]) -> bool {
        std::io::Read::read_exact(&mut self.0, b).is_ok()
    }
    fn eof(&mut self) -> bool {
        self.0.finish().is_ok()
    }
}
fn download_source(
    j: &Journal,
    a: Anchor,
    boot: u64,
    board: &str,
    image: crab_update::recovery::Image,
    signer: &crab_update::control::DeviceSigningKey,
    ep: &crate::transient_tls_probe::Endpoint<'_>,
) -> Result<RoutedDownload, Err> {
    use crab_update::{
        archive_wire::Download,
        control::{wire, Operation, Purpose},
    };
    let req = control_request(j, a, boot, board, Operation::Current)?;
    let mut stream = crate::transient_tls_probe::SdkTls::connect(ep).map_err(|_| Err::Io)?;
    wire::send_route(&mut stream, Purpose::Archive, req).map_err(|_| Err::Io)?;
    attest_control(
        &mut stream,
        &mut read_report_request(req, image, None),
        signer,
        None,
    )?;
    Ok(RoutedDownload(
        Download::begin(
            stream,
            &req.payload().map_err(|_| Err::Integrity)?,
            j.backup(),
        )
        .map_err(|_| Err::Io)?,
    ))
}
#[allow(clippy::too_many_arguments)]
fn restore_crbs(
    parts: &Parts,
    j: &Journal,
    a: Anchor,
    plan: &Plan,
    target: Target,
    obs: MainObservation,
    board: &str,
    signer: &crab_update::control::DeviceSigningKey,
    ep: &crate::transient_tls_probe::Endpoint<'_>,
    authority: &crab_update::lease_receipt::VerifyingKey,
) -> Result<Backup, Err> {
    use crab_master_rs::storage::extents::{archive::Reader, ReclaimStep};
    use crab_update::{
        archive_wire::ArchiveStream,
        control::{wire, Operation, Purpose},
        lease_receipt::verify_fresh,
    };
    let image = plan.main_image();
    let header = parts.header()?;
    let req = control_request(j, a, obs.boot_id, board, Operation::Current)?;
    let mut stream = crate::transient_tls_probe::SdkTls::connect(ep).map_err(|_| Err::Io)?;
    wire::send_route(&mut stream, Purpose::Grant, req).map_err(|_| Err::Io)?;
    attest_control(
        &mut stream,
        &mut read_report_request(req, image, None),
        signer,
        None,
    )?;
    stream.finish_write().map_err(|_| Err::Io)?;
    let grant =
        wire::read_result(&mut stream, crab_update::control::GRANT_BYTES).map_err(|_| Err::Io)?;
    let lease = verify_fresh(&grant, authority, plan, j, a, obs.boot_id, req.nonce)
        .map_err(|_| Err::Denied)?
        .open_lease(a, plan, j, target, obs, &header)
        .map_err(|_| Err::Denied)?
        .into_lease();
    let layout = Layout::transient4("esp32c6").ok_or(Err::Layout)?;
    // Verify a complete authenticated, structurally valid archive before
    // erasing the retired recovery body. No permanent module erase here.
    let mut reader = Reader::open(
        download_source(j, a, obs.boot_id, board, image, signer, ep)?,
        layout,
    )
    .map_err(|_| Err::Integrity)?;
    let mut scratch = [0; 1024];
    while reader.next_entry().map_err(|_| Err::Integrity)?.is_some() {
        while reader.read_body(&mut scratch).map_err(|_| Err::Integrity)? != 0 {}
    }
    reader.finish().map_err(|_| Err::Integrity)?;
    println!("TR4_B_RESTORE_ARCHIVE_VERIFIED bytes={}", j.backup().bytes);
    let stamp = Stamp {
        generation: j.tx().generation,
        transaction: j.tx().id,
        revision: j.revision(),
        boot_id: obs.boot_id,
        role: Role::Restore,
    };
    let permit = RestorePermit(Rc::new(RuntimePermit {
        lease,
        journal: j.clone(),
        stamp,
    }));
    let mut leased = RestoreNor {
        part: parts.all[3],
        region: Region::Leased,
        permit: permit.clone(),
    };
    // Restore owner permits only bounded leased body; interrupted restore
    // is safely restarted from independently durable archive, never active app.
    if !leased.erase(SECTOR, leased.size() - SECTOR) {
        return Err(Err::Io);
    }
    let permanent = RestoreNor {
        part: parts.all[8],
        region: Region::Permanent,
        permit: permit.clone(),
    };
    let mut store = ExtentStorage::open(permanent, Some(leased), permit, stamp, layout)
        .map_err(|_| Err::Integrity)?;
    let mut reader = Reader::open(
        download_source(j, a, obs.boot_id, board, image, signer, ep)?,
        layout,
    )
    .map_err(|_| Err::Integrity)?;
    while store.reclaim_abandoned_next().map_err(|_| Err::Integrity)? != ReclaimStep::Idle {}
    while let Some(entry) = reader.next_entry().map_err(|_| Err::Integrity)? {
        let reserve = store.begin_restore(&entry).map_err(|_| Err::Integrity)? == Restore::Reserved;
        if reserve {
            while store.erase_next().map_err(|_| Err::Io)? {}
        }
        loop {
            let n = reader.read_body(&mut scratch).map_err(|_| Err::Integrity)?;
            if n == 0 {
                break;
            }
            if reserve {
                store.write_next(&scratch[..n]).map_err(|_| Err::Io)?;
            }
        }
        if reserve {
            store.commit().map_err(|_| Err::Integrity)?;
        }
    }
    reader.finish().map_err(|_| Err::Integrity)?;
    let actual = crate::transient_tls_probe::measure(&store).map_err(|_| Err::Integrity)?;
    if actual != j.backup() {
        return Err(Err::Integrity);
    }
    drop(store);
    Ok(actual)
}
#[allow(clippy::too_many_arguments)]
fn restore_lab_run(
    authority: &crab_update::lease_receipt::VerifyingKey,
    bootloader_bytes: u32,
    bootloader_sha: [u8; 32],
    device: &[u8; 32],
    main_key: &[u8; 65],
    rec_key: &[u8; 65],
    ep: &crate::transient_tls_probe::Endpoint<'_>,
) -> Result<(), Err> {
    use crab_update::{
        archive_wire::ArchiveStream,
        control::{self, wire, DeviceSigningKey, Operation, Purpose},
        local_completion::{verify_fresh_install, LocalCheckpoint, LocalRecord, RECEIPT_BYTES},
        preflight::{OtaState, Rights, Slot},
        recovery::Phase,
    };
    let _lock = LOCK.lock().map_err(|_| Err::State)?;
    let parts = Parts::discover()?;
    verify_bootloader(bootloader_bytes, bootloader_sha)?;
    let (mut a, mut j) = restore_record(&parts)?;
    let mk = crab_update::lease_receipt::VerifyingKey::from_sec1_bytes(main_key)
        .map_err(|_| Err::Denied)?;
    let rk = crab_update::lease_receipt::VerifyingKey::from_sec1_bytes(rec_key)
        .map_err(|_| Err::Denied)?;
    let signer = DeviceSigningKey::from_slice(device).map_err(|_| Err::Denied)?;
    if [authority, signer.verifying_key()].contains(&&mk)
        || [authority, signer.verifying_key()].contains(&&rk)
        || signer.verifying_key() == authority
    {
        return Err(Err::Denied);
    }
    let offer = load_restore_offer()?;
    #[cfg(feature = "transient4-compact-plan")]
    let plan = {
        let old = read_local()?.ok_or(Err::Denied)?;
        let (image, seq, epoch) =
            crab_update::local_completion::image_identity(&old.receipt, authority)
                .map_err(|_| Err::Denied)?;
        // Identity is signed by pinned authority, and resulting binding is
        // checked against the actual anchored journal before any operation.
        offer
            .authorize(
                &actual_board()?,
                image,
                seq,
                epoch,
                &mk,
                &rk,
                Rights {
                    authenticated: true,
                    core: true,
                    components: true,
                },
            )
            .map_err(|_| Err::Denied)?
    };
    #[cfg(not(feature = "transient4-compact-plan"))]
    let plan = offer
        .authorize(
            &mk,
            "lab-main",
            &rk,
            "lab-recovery",
            Rights {
                authenticated: true,
                core: true,
                components: true,
            },
        )
        .map_err(|_| Err::Denied)?;
    if offer.transaction != j.tx()
        || !j.matches(&plan)
        || plan.board_id() != actual_board()?
        || !matches!(
            j.phase(),
            Phase::MainTrial
                | Phase::MainConfirmed
                | Phase::Handoff
                | Phase::Restoring
                | Phase::Complete
        )
    {
        return Err(Err::Denied);
    }
    let image = plan.main_image();
    if unsafe { s::esp_ota_get_running_partition() } != parts.all[2].0
        || unsafe { s::esp_ota_get_boot_partition() } != parts.all[2].0
        || parts.main_hash(image.bytes as usize)? != image.sha256
    {
        return Err(Err::Integrity);
    }
    let mut state = 0;
    ok(unsafe { s::esp_ota_get_state_partition(parts.all[2].0, &mut state) })?;
    crate::board::probe_restored_main_health().map_err(|_| Err::State)?;
    if state == s::esp_ota_img_states_t_ESP_OTA_IMG_PENDING_VERIFY {
        if j.phase() != Phase::MainTrial {
            return Err(Err::Denied);
        }
        ok(unsafe { s::esp_ota_mark_app_valid_cancel_rollback() })?;
    } else if state != s::esp_ota_img_states_t_ESP_OTA_IMG_VALID {
        return Err(Err::State);
    }
    parts.current_main()?;
    let boot = restore_boot_floor(&j)?;
    let board = actual_board()?;
    (j, a) = restore_reconcile(
        &parts, &j, a, &plan, boot, &board, image, &signer, ep, authority,
    )?;
    let target = Target {
        geometry: Geometry::for_chip("esp32c6").ok_or(Err::Layout)?,
        exact_bootloader_verified: true,
        exact_partition_table_verified: true,
        flash_encryption_enabled: false,
        skip_validate_always: false,
        skip_validate_on_power_on: false,
        skip_validate_in_deep_sleep: false,
        exclusive_storage_lock: true,
        outputs_inhibited: true,
    };
    let observe = |j: &Journal, backup: bool| MainObservation {
        tx: j.tx(),
        revision: j.revision(),
        running: Slot::A,
        active_selected: Some(Slot::A),
        ota_state: OtaState::Valid,
        healthy: true,
        sha256: image.sha256,
        boot_id: boot,
        sequence: plan.sequence(),
        security_epoch: plan.security_epoch(),
        backup: backup.then(|| j.backup()),
    };
    if j.phase() == Phase::MainTrial {
        routed_grant(
            &j,
            a,
            boot,
            &board,
            Operation::Current,
            image,
            &signer,
            ep,
            authority,
        )?;
        (j, a) = routed_advance(
            &parts,
            &j,
            a,
            &plan,
            boot,
            &board,
            Operation::MainConfirm,
            Evidence::MainBoot {
                image,
                boot_id: boot,
                confirmed: true,
            },
            image,
            &signer,
            ep,
            authority,
        )?;
        println!("TR4_B_MAIN_CONFIRMED rev={}", j.revision());
    }
    if j.phase() == Phase::MainConfirmed {
        routed_grant(
            &j,
            a,
            boot,
            &board,
            Operation::Handoff,
            image,
            &signer,
            ep,
            authority,
        )?;
        let proof = retire_old_recovery(&parts, &j, &plan, target, observe(&j, true))?;
        (j, a) = routed_advance(
            &parts,
            &j,
            a,
            &plan,
            boot,
            &board,
            Operation::Handoff,
            proof.value,
            image,
            &signer,
            ep,
            authority,
        )?;
        println!("TR4_B_HANDOFF rev={}", j.revision());
    }
    if j.phase() == Phase::Handoff {
        if parts.header()?.iter().any(|b| *b != 0xff) {
            return Err(Err::Integrity);
        }
        routed_grant(
            &j,
            a,
            boot,
            &board,
            Operation::RestoreOwn,
            image,
            &signer,
            ep,
            authority,
        )?;
        (j, a) = routed_advance(
            &parts,
            &j,
            a,
            &plan,
            boot,
            &board,
            Operation::RestoreOwn,
            Evidence::RestoreOwnership,
            image,
            &signer,
            ep,
            authority,
        )?;
    }
    if j.phase() == Phase::Restoring {
        let actual = restore_crbs(
            &parts,
            &j,
            a,
            &plan,
            target,
            observe(&j, true),
            &board,
            &signer,
            ep,
            authority,
        )?;
        routed_grant(
            &j,
            a,
            boot,
            &board,
            Operation::RestoreComplete,
            image,
            &signer,
            ep,
            authority,
        )?;
        (j, a) = routed_advance(
            &parts,
            &j,
            a,
            &plan,
            boot,
            &board,
            Operation::RestoreComplete,
            Evidence::RestoreReadback(actual),
            image,
            &signer,
            ep,
            authority,
        )?;
        println!("TR4_B_RESTORED rev={} bytes={}", j.revision(), actual.bytes);
    }
    if j.phase() != Phase::Complete {
        return Err(Err::State);
    }
    let req = control_request(&j, a, boot, &board, Operation::Current)?;
    let mut stream = crate::transient_tls_probe::SdkTls::connect(ep).map_err(|_| Err::Io)?;
    wire::send_route(&mut stream, Purpose::Completion, req).map_err(|_| Err::Io)?;
    attest_control(
        &mut stream,
        &mut read_report_request(req, image, None),
        &signer,
        None,
    )?;
    stream.finish_write().map_err(|_| Err::Io)?;
    let receipt: [u8; RECEIPT_BYTES] = wire::read_result(&mut stream, RECEIPT_BYTES)
        .map_err(|_| Err::Io)?
        .try_into()
        .map_err(|_| Err::Integrity)?;
    let (checkpoint, _) = verify_fresh_install(
        &receipt,
        authority,
        &plan,
        &j,
        a,
        req.nonce,
        target,
        observe(&j, false),
        image.bytes,
        &parts.header()?,
    )
    .map_err(|_| Err::Denied)?;
    let next = LocalRecord {
        checkpoint,
        receipt,
    };
    let old = read_local()?;
    write_local(old.as_ref(), &next)?;
    println!("TR4_B_COMPLETE boot={} rev={}", boot, j.revision());
    Ok(())
}
