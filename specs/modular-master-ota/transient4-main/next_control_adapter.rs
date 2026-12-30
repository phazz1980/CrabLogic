#[cfg(feature = "transient4-compact-plan")]
use crab_update::next_transaction::CompactOffer as LabOffer;
#[cfg(not(feature = "transient4-compact-plan"))]
use crab_update::next_transaction::Offer as LabOffer;
// Appended only to the explicit next-generation synthetic runtime lab.
// Holds the exclusive lock from control_current_lab; actual Master has
// already quiesced. This stage never erases module or application data.
#[derive(Clone)]
struct ReadPermit(Rc<RuntimePermit>);
impl Authority for ReadPermit {
    fn allows(&self, stamp: Stamp, address: Address, len: usize, access: Access) -> bool {
        access == Access::Read && self.0.allows(stamp, address, len, access)
    }
}
struct ReadNor {
    part: Part,
    region: Region,
    permit: ReadPermit,
}
impl Flash for ReadNor {
    fn size(&self) -> usize {
        self.part.size()
    }
    fn read(&self, at: usize, buf: &mut [u8]) -> bool {
        self.permit.allows(
            self.permit.0.stamp,
            Address {
                region: self.region,
                offset: at,
            },
            buf.len(),
            Access::Read,
        ) && self
            .part
            .read(
                at,
                buf,
                if self.region == Region::Leased {
                    SECTOR
                } else {
                    0
                },
            )
            .is_ok()
    }
    fn write(&mut self, _: usize, _: &[u8]) -> bool {
        false
    }
    fn erase(&mut self, _: usize, _: usize) -> bool {
        false
    }
}
fn read_store(
    parts: &Parts,
    lease: Lease,
    j: &Journal,
    boot: u64,
    role: Role,
) -> Result<ExtentStorage<ReadNor, ReadNor, ReadPermit>, Err> {
    let stamp = Stamp {
        generation: j.tx().generation,
        transaction: j.tx().id,
        revision: j.revision(),
        boot_id: boot,
        role,
    };
    let p = ReadPermit(Rc::new(RuntimePermit {
        lease,
        journal: j.clone(),
        stamp,
    }));
    ExtentStorage::open(
        ReadNor {
            part: parts.all[8],
            region: Region::Permanent,
            permit: p.clone(),
        },
        Some(ReadNor {
            part: parts.all[3],
            region: Region::Leased,
            permit: p.clone(),
        }),
        p,
        stamp,
        Layout::transient4("esp32c6").ok_or(Err::Layout)?,
    )
    .map_err(|_| Err::Integrity)
}
fn prepare_inactive(parts: &Parts, old: Anchor, next: Anchor, j: &Journal) -> Result<(), Err> {
    if mirror_load()? != old || !anchor_successor(old, next) {
        return Err(Err::State);
    }
    let Anchor::Committed { slot, .. } = next else {
        return Err(Err::State);
    };
    let bytes =
        crab_update::recovery_journal::encode_anchored_record(j, next).ok_or(Err::Integrity)?;
    let p = parts.all[match slot {
        RecordSlot::A => 5,
        RecordSlot::B => 6,
    }];
    p.erase(0, SECTOR, 0)?;
    let mut readback = Box::new([0; RECORD_BYTES]);
    p.read(0, readback.as_mut_slice(), 0)?;
    if readback.iter().any(|b| *b != 0xff) {
        return Err(Err::Integrity);
    }
    for (i, b) in bytes.chunks(PROGRAM_BYTES).enumerate() {
        if b.iter().any(|v| *v != 0xff) {
            p.write(i * PROGRAM_BYTES, b, 0)?;
        }
    }
    p.read(0, readback.as_mut_slice(), 0)?;
    if readback.as_slice() != bytes
        || crab_update::recovery_journal::decode_anchored_record(&readback, next).as_ref()
            != Some(j)
    {
        return Err(Err::Integrity);
    }
    Ok(())
}
fn persist_offer(offer: &LabOffer) -> Result<(), Err> {
    let mut bytes = Vec::new();
    offer.write_to(&mut bytes).map_err(|_| Err::Integrity)?;
    if bytes.len() > 8192 {
        return Err(Err::Bounds);
    }
    let h = nvs_open(true)?;
    ok(unsafe {
        s::nvs_set_blob(
            h.0,
            c"next_plan".as_ptr(),
            bytes.as_ptr().cast(),
            bytes.len(),
        )
    })?;
    ok(unsafe { s::nvs_commit(h.0) })?;
    drop(h);
    let h = nvs_open(false)?;
    let mut out = vec![0; bytes.len()];
    let mut len = out.len();
    ok(unsafe {
        s::nvs_get_blob(
            h.0,
            c"next_plan".as_ptr(),
            out.as_mut_ptr().cast(),
            &mut len,
        )
    })?;
    if len != bytes.len() || out != bytes {
        return Err(Err::Integrity);
    }
    Ok(())
}
fn control_request(
    j: &Journal,
    anchor: Anchor,
    boot: u64,
    board: &str,
    op: crab_update::control::Operation,
) -> Result<crab_update::control::Request, Err> {
    let mut nonce = [0; 32];
    unsafe {
        s::esp_fill_random(nonce.as_mut_ptr().cast(), nonce.len());
    }
    if nonce == [0; 32] {
        return Err(Err::Integrity);
    }
    Ok(crab_update::control::Request {
        op,
        anchor,
        tx_id: j.tx().id,
        plan_binding: j.binding(),
        board_hash: Sha256::digest(board.as_bytes()).into(),
        boot_id: boot,
        nonce,
        journal_boot_id: j.boot_id(),
    })
}
fn read_report_request(
    req: crab_update::control::Request,
    image: crab_update::recovery::Image,
    prepared: Option<crab_update::control::Prepared>,
) -> crab_update::control::AuthenticatedDevice {
    use crab_update::preflight::{Rights, Slot};
    crab_update::control::AuthenticatedDevice {
        request: req,
        device_key_hash: [0; 32],
        signature: [0; 64],
        image,
        running: Slot::A,
        selected: Slot::A,
        confirmed: true,
        maintenance: true,
        rights: Rights {
            authenticated: true,
            core: true,
            components: true,
        },
        prepared,
    }
}
fn attest_control(
    stream: &mut crate::transient_tls_probe::SdkTls,
    report: &mut crab_update::control::AuthenticatedDevice,
    signer: &crab_update::control::DeviceSigningKey,
    intent: Option<crab_update::next_transaction::NextIntent>,
) -> Result<(), Err> {
    use crab_update::control::{self, wire};
    let (challenge, next) = wire::read_challenge(stream).map_err(|_| Err::Io)?;
    if next != intent.is_some() {
        return Err(Err::Denied);
    }
    control::sign_report(report, challenge, signer).map_err(|_| Err::Denied)?;
    let next_sig = intent
        .map(|i| control::sign_next(report, challenge, i, signer))
        .transpose()
        .map_err(|_| Err::Denied)?;
    wire::send_report(stream, report, challenge, next_sig).map_err(|_| Err::Io)
}
#[allow(clippy::too_many_arguments)]
fn control_next_lab(
    parts: &Parts,
    local: &crab_update::local_completion::LocalRecord,
    old: &Journal,
    target: Target,
    obs: MainObservation,
    header: &[u8],
    signer: &crab_update::control::DeviceSigningKey,
    endpoint: &crate::transient_tls_probe::Endpoint<'_>,
    authority: &crab_update::lease_receipt::VerifyingKey,
    main_key: &[u8; 65],
    rec_key: &[u8; 65],
) -> Result<(), Err> {
    use crate::transient_tls_probe::SdkTls;
    use crab_update::{
        archive_wire::{ArchiveStream, Upload},
        control::{self, wire, Operation, Prepared},
        lease_receipt::verify_fresh,
        local_completion::{image_identity, verify_local},
        next_transaction::NextIntent,
        preflight::Rights,
    };
    use std::io::Write;
    let board = actual_board()?;
    let (image, seq, epoch) = image_identity(&local.receipt, authority).map_err(|_| Err::Denied)?;
    let lease = verify_local(
        &local.receipt,
        authority,
        &board,
        old,
        local.checkpoint,
        target,
        obs,
        image.bytes,
        header,
    )
    .map_err(|_| Err::Denied)?;
    let store = read_store(parts, lease, old, obs.boot_id, Role::Storage)?;
    let backup = crate::transient_tls_probe::measure(&store).map_err(|_| Err::Integrity)?;
    drop(store);
    println!("TR4_NEXT_MEASURE bytes={}", backup.bytes);
    let req = control_request(
        old,
        local.checkpoint.anchor,
        obs.boot_id,
        &board,
        Operation::Current,
    )?;
    let mut stream = SdkTls::connect(endpoint).map_err(|_| Err::Io)?;
    #[cfg(feature = "transient4-live-route")]
    wire::send_route(&mut stream, control::Purpose::Next, req).map_err(|_| Err::Io)?;
    #[cfg(not(feature = "transient4-live-route"))]
    wire::send_request(&mut stream, req).map_err(|_| Err::Io)?;
    let offer = LabOffer::read_from(&mut stream).map_err(|_| Err::Io)?;
    let mk = crab_update::lease_receipt::VerifyingKey::from_sec1_bytes(main_key)
        .map_err(|_| Err::Denied)?;
    let rk = crab_update::lease_receipt::VerifyingKey::from_sec1_bytes(rec_key)
        .map_err(|_| Err::Denied)?;
    if [&mk, &rk].contains(&authority) || [&mk, &rk].contains(&signer.verifying_key()) {
        return Err(Err::Denied);
    }
    #[cfg(feature = "transient4-compact-plan")]
    let plan = offer
        .authorize(
            &board,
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
        .map_err(|_| Err::Denied)?;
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
    let (intent, j) = NextIntent::prepare(
        old,
        req.anchor,
        &board,
        image,
        seq,
        epoch,
        &plan,
        offer.transaction,
        backup,
    )
    .map_err(|_| Err::Denied)?;
    persist_offer(&offer)?;
    prepare_inactive(parts, req.anchor, intent.prepared_anchor, &j)?;
    // Live snapshot digest is proposed on the pinned TLS stream. The host
    // must independently derive the exact inactive record and verify our
    // fresh second signature before its CAS.
    intent.write_proposal(&mut stream).map_err(|_| Err::Io)?;
    let mut report = read_report_request(req, image, None);
    attest_control(&mut stream, &mut report, signer, Some(intent))?;
    stream.finish_write().map_err(|_| Err::Io)?;
    let ack = wire::read_result(&mut stream, control::COMMIT_BYTES).map_err(|_| Err::Io)?;
    control::verify_commit(&ack, authority, req, intent.prepared_anchor)
        .map_err(|_| Err::Denied)?;
    if !mirror_cas(req.anchor, intent.prepared_anchor)? {
        return Err(Err::State);
    }
    println!(
        "TR4_NEXT_PREPARED generation={} revision={}",
        j.tx().generation,
        j.revision()
    );
    // New fresh Current is needed to open the read-only Prepared lease.
    let req2 = control_request(
        &j,
        intent.prepared_anchor,
        obs.boot_id,
        &board,
        Operation::Current,
    )?;
    let mut stream = SdkTls::connect(endpoint).map_err(|_| Err::Io)?;
    #[cfg(feature = "transient4-live-route")]
    wire::send_route(&mut stream, control::Purpose::Grant, req2).map_err(|_| Err::Io)?;
    #[cfg(not(feature = "transient4-live-route"))]
    wire::send_request(&mut stream, req2).map_err(|_| Err::Io)?;
    attest_control(
        &mut stream,
        &mut read_report_request(req2, image, None),
        signer,
        None,
    )?;
    stream.finish_write().map_err(|_| Err::Io)?;
    let grant = wire::read_result(&mut stream, control::GRANT_BYTES).map_err(|_| Err::Io)?;
    let mut new_obs = obs;
    new_obs.tx = j.tx();
    new_obs.revision = j.revision();
    let lease = verify_fresh(
        &grant,
        authority,
        &plan,
        &j,
        intent.prepared_anchor,
        obs.boot_id,
        req2.nonce,
    )
    .map_err(|_| Err::Denied)?
    .open_lease(intent.prepared_anchor, &plan, &j, target, new_obs, header)
    .map_err(|_| Err::Denied)?
    .into_lease();
    let store = read_store(parts, lease, &j, obs.boot_id, Role::Snapshot)?;
    if crate::transient_tls_probe::measure(&store).map_err(|_| Err::Integrity)? != backup {
        return Err(Err::Integrity);
    }
    let r3 = control_request(
        &j,
        intent.prepared_anchor,
        obs.boot_id,
        &board,
        Operation::Current,
    )?;
    let mut stream = SdkTls::connect(endpoint).map_err(|_| Err::Io)?;
    #[cfg(feature = "transient4-live-route")]
    wire::send_route(&mut stream, control::Purpose::Archive, r3).map_err(|_| Err::Io)?;
    #[cfg(not(feature = "transient4-live-route"))]
    wire::send_request(&mut stream, r3).map_err(|_| Err::Io)?;
    attest_control(
        &mut stream,
        &mut read_report_request(r3, image, None),
        signer,
        None,
    )?;
    struct Sink(Upload<SdkTls>);
    impl crab_master_rs::storage::extents::archive::Sink for Sink {
        fn write_all(&mut self, b: &[u8]) -> bool {
            self.0.write_all(b).is_ok()
        }
    }
    let mut sink = Sink(
        Upload::begin(stream, &r3.payload().map_err(|_| Err::Integrity)?, backup)
            .map_err(|_| Err::Io)?,
    );
    if store.write_archive(&mut sink).map_err(|_| Err::Integrity)? != backup.bytes as usize {
        return Err(Err::Integrity);
    }
    sink.0.finish().map_err(|_| Err::Io)?;
    drop(store);
    println!("TR4_NEXT_ARCHIVE bytes={}", backup.bytes);
    // Durable archive proof is checked on host before signing exact CAS.
    let evidence = Proof {
        tx: j.tx(),
        revision: j.revision(),
        value: Evidence::BackupDurable(backup),
    };
    let confirmed = j.next(&plan, evidence).map_err(|_| Err::Denied)?;
    let Anchor::Committed { slot, .. } = intent.prepared_anchor else {
        return Err(Err::State);
    };
    let anchor = Anchor::Committed {
        slot: match slot {
            RecordSlot::A => RecordSlot::B,
            RecordSlot::B => RecordSlot::A,
        },
        generation: j.tx().generation,
        revision: confirmed.revision(),
        sha256: crab_update::recovery_journal::record_digest(&confirmed).ok_or(Err::Integrity)?,
    };
    let req4 = control_request(
        &j,
        intent.prepared_anchor,
        obs.boot_id,
        &board,
        Operation::BackupDurable,
    )?;
    prepare_inactive(parts, req4.anchor, anchor, &confirmed)?;
    let mut stream = SdkTls::connect(endpoint).map_err(|_| Err::Io)?;
    #[cfg(feature = "transient4-live-route")]
    wire::send_route(&mut stream, control::Purpose::Advance, req4).map_err(|_| Err::Io)?;
    #[cfg(not(feature = "transient4-live-route"))]
    wire::send_request(&mut stream, req4).map_err(|_| Err::Io)?;
    attest_control(
        &mut stream,
        &mut read_report_request(
            req4,
            image,
            Some(Prepared {
                anchor,
                proof: evidence,
            }),
        ),
        signer,
        None,
    )?;
    stream.finish_write().map_err(|_| Err::Io)?;
    let ack = wire::read_result(&mut stream, control::COMMIT_BYTES).map_err(|_| Err::Io)?;
    control::verify_commit(&ack, authority, req4, anchor).map_err(|_| Err::Denied)?;
    if !mirror_cas(req4.anchor, anchor)? {
        return Err(Err::State);
    }
    println!(
        "TR4_NEXT_BACKUP_DURABLE generation={} revision={}",
        confirmed.tx().generation,
        confirmed.revision()
    );
    handoff_after_backup(
        parts,
        &confirmed,
        anchor,
        &plan,
        image,
        seq,
        epoch,
        obs.boot_id,
        &board,
        signer,
        endpoint,
        authority,
        &mk,
        &rk,
    )
}
