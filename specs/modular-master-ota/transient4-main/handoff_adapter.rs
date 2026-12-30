// Appended only to explicit synthetic handoff lab. Caller holds exclusive
// storage lock and real Master already quiesced + revoked all views.
use std::io::Read as ControlRead;
fn persist_recovery_seed(
    parts: &Parts,
    j: &Journal,
    anchor: Anchor,
    plan: &Plan,
    image: crab_update::recovery::Image,
    sequence: u64,
    epoch: u32,
    boot: u64,
    board: &str,
    signer: &crab_update::control::DeviceSigningKey,
    endpoint: &crate::transient_tls_probe::Endpoint<'_>,
    authority: &crab_update::lease_receipt::VerifyingKey,
    mk: &crab_update::lease_receipt::VerifyingKey,
    rk: &crab_update::lease_receipt::VerifyingKey,
) -> Result<(), Err> {
    if mirror_load()? != anchor
        || !matches!(
            j.phase(),
            crab_update::recovery::Phase::BackupDurable
                | crab_update::recovery::Phase::RecoveryOwned
                | crab_update::recovery::Phase::RecoveryStaged
        )
        || parts.main_hash(image.bytes as usize)? != image.sha256
        || !plan.matches_old_main(sequence, epoch, &image.sha256)
        || plan.board_id() != board
    {
        return Err(Err::Denied);
    }
    let mut b = [0u8; 544];
    b[..8].copy_from_slice(b"TR4LABS1");
    fn text(dst: &mut [u8], value: &[u8]) -> Result<(), Err> {
        if value.is_empty()
            || value.len() >= dst.len()
            || value.iter().any(|b| !(33..=126).contains(b))
        {
            return Err(Err::Bounds);
        }
        dst[..value.len()].copy_from_slice(value);
        Ok(())
    }
    text(&mut b[8..73], board.as_bytes())?;
    text(&mut b[73..138], b"0.0.2")?; // explicit synthetic old manifest version
    b[138..170].copy_from_slice(&image.sha256);
    b[170..178].copy_from_slice(&sequence.to_le_bytes());
    b[178..182].copy_from_slice(&epoch.to_le_bytes());
    for (out, k) in [
        (182, authority),
        (247, mk),
        (312, rk),
        (377, signer.verifying_key()),
    ] {
        b[out..out + 65].copy_from_slice(k.to_encoded_point(false).as_bytes());
    }
    text(&mut b[442..458], endpoint.host.to_bytes())?;
    b[458..460].copy_from_slice(&endpoint.port.to_le_bytes());
    let rec = plan.recovery_image();
    let main = plan.main_image();
    b[460..464].copy_from_slice(&rec.bytes.to_le_bytes());
    b[464..496].copy_from_slice(&rec.sha256);
    b[496..500].copy_from_slice(&main.bytes.to_le_bytes());
    b[500..532].copy_from_slice(&main.sha256);
    b[532..540].copy_from_slice(&boot.to_le_bytes());
    let crc = crc32fast::hash(&b[..540]);
    b[540..].copy_from_slice(&crc.to_le_bytes());
    let key = signer.to_bytes();
    let now = unsafe { s::time(ptr::null_mut()) };
    if now <= 0 {
        return Err(Err::State);
    }
    let mut h = 0;
    ok(unsafe {
        s::nvs_open_from_partition(
            c"ota_anchor".as_ptr(),
            c"tr4lab".as_ptr(),
            s::nvs_open_mode_t_NVS_READWRITE,
            &mut h,
        )
    })?;
    let h = Nvs(h);
    let fields: [(&CStr, &[u8]); 5] = [
        (c"seed", &b),
        (c"device", key.as_ref()),
        (c"tls_ca", endpoint.ca.to_bytes_with_nul()),
        (c"tls_cert", endpoint.certificate.to_bytes_with_nul()),
        (c"tls_key", endpoint.private_key.to_bytes_with_nul()),
    ];
    for (name, value) in fields {
        if value.len() > 4096 {
            return Err(Err::Bounds);
        }
        ok(unsafe { s::nvs_set_blob(h.0, name.as_ptr(), value.as_ptr().cast(), value.len()) })?;
    }
    ok(unsafe { s::nvs_set_str(h.0, c"tls_name".as_ptr(), endpoint.server_name.as_ptr()) })?;
    ok(unsafe { s::nvs_set_u64(h.0, c"tls_time".as_ptr(), now as u64) })?;
    ok(unsafe { s::nvs_set_u64(h.0, c"boot".as_ptr(), boot) })?;
    ok(unsafe { s::nvs_commit(h.0) })?;
    drop(h);
    let mut h = 0;
    ok(unsafe {
        s::nvs_open_from_partition(
            c"ota_anchor".as_ptr(),
            c"tr4lab".as_ptr(),
            s::nvs_open_mode_t_NVS_READONLY,
            &mut h,
        )
    })?;
    let h = Nvs(h);
    for (name, value) in fields {
        let mut out = vec![0; value.len()];
        let mut len = out.len();
        ok(unsafe { s::nvs_get_blob(h.0, name.as_ptr(), out.as_mut_ptr().cast(), &mut len) })?;
        let matches = len == value.len() && out == value;
        out.fill(0);
        if !matches {
            return Err(Err::Integrity);
        }
    }
    let mut actual = [0u8; 64];
    let mut n = actual.len();
    ok(unsafe {
        s::nvs_get_str(
            h.0,
            c"tls_name".as_ptr(),
            actual.as_mut_ptr().cast(),
            &mut n,
        )
    })?;
    if actual.get(..n) != Some(endpoint.server_name.to_bytes_with_nul()) {
        return Err(Err::Integrity);
    }
    let mut check = 0;
    ok(unsafe { s::nvs_get_u64(h.0, c"boot".as_ptr(), &mut check) })?;
    if check != boot {
        return Err(Err::Integrity);
    }
    ok(unsafe { s::nvs_get_u64(h.0, c"tls_time".as_ptr(), &mut check) })?;
    if check != now as u64 {
        return Err(Err::Integrity);
    }
    Ok(())
}
#[allow(clippy::too_many_arguments)]
fn routed_grant(
    j: &Journal,
    a: Anchor,
    boot: u64,
    board: &str,
    op: crab_update::control::Operation,
    image: crab_update::recovery::Image,
    signer: &crab_update::control::DeviceSigningKey,
    endpoint: &crate::transient_tls_probe::Endpoint<'_>,
    key: &crab_update::lease_receipt::VerifyingKey,
) -> Result<(), Err> {
    use crab_update::{
        archive_wire::ArchiveStream,
        control::{self, wire, Purpose},
    };
    let req = control_request(j, a, boot, board, op)?;
    let mut stream = crate::transient_tls_probe::SdkTls::connect(endpoint).map_err(|_| Err::Io)?;
    wire::send_route(&mut stream, Purpose::Grant, req).map_err(|_| Err::Io)?;
    attest_control(
        &mut stream,
        &mut read_report_request(req, image, None),
        signer,
        None,
    )?;
    stream.finish_write().map_err(|_| Err::Io)?;
    let grant = wire::read_result(&mut stream, control::GRANT_BYTES).map_err(|_| Err::Io)?;
    control::verify_grant(&grant, key, req).map_err(|_| Err::Denied)
}
#[allow(clippy::too_many_arguments)]
fn routed_advance(
    parts: &Parts,
    j: &Journal,
    a: Anchor,
    plan: &Plan,
    boot: u64,
    board: &str,
    op: crab_update::control::Operation,
    evidence: Evidence,
    image: crab_update::recovery::Image,
    signer: &crab_update::control::DeviceSigningKey,
    endpoint: &crate::transient_tls_probe::Endpoint<'_>,
    key: &crab_update::lease_receipt::VerifyingKey,
) -> Result<(Journal, Anchor), Err> {
    use crab_update::{
        archive_wire::ArchiveStream,
        control::{self, wire, Prepared, Purpose},
    };
    let proof = Proof {
        tx: j.tx(),
        revision: j.revision(),
        value: evidence,
    };
    let next = j.next(plan, proof).map_err(|_| Err::Denied)?;
    let Anchor::Committed { slot, .. } = a else {
        return Err(Err::State);
    };
    let next_anchor = Anchor::Committed {
        slot: match slot {
            RecordSlot::A => RecordSlot::B,
            RecordSlot::B => RecordSlot::A,
        },
        generation: next.tx().generation,
        revision: next.revision(),
        sha256: crab_update::recovery_journal::record_digest(&next).ok_or(Err::Integrity)?,
    };
    prepare_inactive(parts, a, next_anchor, &next)?;
    let req = control_request(j, a, boot, board, op)?;
    let mut stream = crate::transient_tls_probe::SdkTls::connect(endpoint).map_err(|_| Err::Io)?;
    wire::send_route(&mut stream, Purpose::Advance, req).map_err(|_| Err::Io)?;
    attest_control(
        &mut stream,
        &mut read_report_request(
            req,
            image,
            Some(Prepared {
                anchor: next_anchor,
                proof,
            }),
        ),
        signer,
        None,
    )?;
    stream.finish_write().map_err(|_| Err::Io)?;
    let ack = wire::read_result(&mut stream, control::COMMIT_BYTES).map_err(|_| Err::Io)?;
    control::verify_commit(&ack, key, req, next_anchor).map_err(|_| Err::Denied)?;
    #[cfg(feature = "transient4-old-main-cut")]
    if op == crab_update::control::Operation::RecoveryOwn {
        println!("TR4_A_CUT_AFTER_AUTHORITY_COMMIT_BEFORE_MIRROR");
        std::thread::sleep(std::time::Duration::from_millis(100));
        unsafe { s::esp_restart() };
    }
    #[cfg(feature = "transient4-reconcile-cut")]
    if op == crab_update::control::Operation::Handoff {
        println!("TR4_B_CUT_AFTER_AUTHORITY_COMMIT_BEFORE_MIRROR");
        std::thread::sleep(std::time::Duration::from_millis(100));
        unsafe { s::esp_restart() };
    }
    if !mirror_cas(a, next_anchor)? {
        return Err(Err::State);
    }
    Ok((next, next_anchor))
}
#[allow(clippy::too_many_arguments)]
fn receive_recovery_image(
    parts: &Parts,
    j: &Journal,
    a: Anchor,
    plan: &Plan,
    boot: u64,
    board: &str,
    image: crab_update::recovery::Image,
    signer: &crab_update::control::DeviceSigningKey,
    endpoint: &crate::transient_tls_probe::Endpoint<'_>,
    key: &crab_update::lease_receipt::VerifyingKey,
) -> Result<(), Err> {
    use crab_update::{
        archive_wire::ArchiveStream,
        control::{self, wire, Operation, Purpose},
    };
    if j.phase() != crab_update::recovery::Phase::RecoveryOwned || mirror_load()? != a {
        return Err(Err::Denied);
    }
    parts.current_main()?;
    let req = control_request(j, a, boot, board, Operation::RecoveryStage)?;
    let mut stream = crate::transient_tls_probe::SdkTls::connect(endpoint).map_err(|_| Err::Io)?;
    wire::send_route(&mut stream, Purpose::RecoveryImage, req).map_err(|_| Err::Io)?;
    attest_control(
        &mut stream,
        &mut read_report_request(req, image, None),
        signer,
        None,
    )?;
    stream.finish_write().map_err(|_| Err::Io)?;
    let grant = wire::read_result_prefix(&mut stream, control::GRANT_BYTES).map_err(|_| Err::Io)?;
    control::verify_grant(&grant, key, req).map_err(|_| Err::Denied)?;
    let rec = plan.recovery_image();
    let mut h = [0; 48];
    stream.read_exact(&mut h).map_err(|_| Err::Io)?;
    let lengths = [
        u32::from_le_bytes(h[8..12].try_into().unwrap()),
        u32::from_le_bytes(h[12..16].try_into().unwrap()),
    ];
    if &h[..8] != b"TR4RS1\0\0"
        || lengths
            .iter()
            .any(|n| *n == 0 || *n as usize > crab_update::manifest::MAX_MANIFEST)
        || h[16..20] != rec.bytes.to_le_bytes()
        || h[20..28] != j.tx().generation.to_le_bytes()
        || h[28..44] != j.tx().id
        || h[44..48] != j.revision().to_le_bytes()
    {
        return Err(Err::Integrity);
    }
    let mut scratch = [0u8; 2048];
    for (role, n) in lengths.into_iter().enumerate() {
        let mut hash = Sha256::new();
        let mut at = 0usize;
        while at < n as usize {
            let len = (n as usize - at).min(scratch.len());
            stream
                .read_exact(&mut scratch[..len])
                .map_err(|_| Err::Io)?;
            hash.update(&scratch[..len]);
            at += len;
        }
        let mut signature = [0u8; 64];
        stream.read_exact(&mut signature).map_err(|_| Err::Io)?;
        plan.verify_manifest_digest_signature(role, hash.finalize().into(), &signature)
            .map_err(|_| Err::Denied)?;
    }
    let rec_part = parts.all[3];
    if rec.bytes == 0
        || rec.bytes % 16 != 0
        || rec.bytes as usize > rec_part.size()
        || unsafe { s::esp_ota_get_next_update_partition(parts.all[2].0) } != rec_part.0
    {
        return Err(Err::Layout);
    }
    // Real irreversible reservation is now authorized by signed exact phase
    // and independently verified host archive, and old main remains valid.
    let mut handle = 0;
    ok(unsafe { s::esp_ota_begin(rec_part.0, rec.bytes as usize, &mut handle) })?;
    let result = (|| {
        let mut hash = Sha256::new();
        let mut at = 0usize;
        while at < rec.bytes as usize {
            let n = (rec.bytes as usize - at).min(scratch.len());
            stream.read_exact(&mut scratch[..n]).map_err(|_| Err::Io)?;
            hash.update(&scratch[..n]);
            ok(unsafe { s::esp_ota_write(handle, scratch.as_ptr().cast(), n) })?;
            at += n;
        }
        if stream.read(&mut [0u8; 1]).map_err(|_| Err::Io)? != 0
            || <[u8; 32]>::from(hash.finalize()) != rec.sha256
        {
            return Err(Err::Integrity);
        }
        Ok(())
    })();
    if let Err(e) = result {
        unsafe { s::esp_ota_abort(handle) };
        return Err(e);
    }
    ok(unsafe { s::esp_ota_end(handle) })?;
    let mut hash = Sha256::new();
    let mut at = 0;
    while at < rec.bytes as usize {
        let n = (rec.bytes as usize - at).min(scratch.len());
        rec_part.read(at, &mut scratch[..n], 0)?;
        hash.update(&scratch[..n]);
        at += n;
    }
    if <[u8; 32]>::from(hash.finalize()) != rec.sha256 {
        return Err(Err::Integrity);
    }
    parts.current_main()?;
    Ok(())
}
#[allow(clippy::too_many_arguments)]
fn handoff_after_backup(
    parts: &Parts,
    j: &Journal,
    anchor: Anchor,
    plan: &Plan,
    image: crab_update::recovery::Image,
    sequence: u64,
    epoch: u32,
    boot: u64,
    board: &str,
    signer: &crab_update::control::DeviceSigningKey,
    endpoint: &crate::transient_tls_probe::Endpoint<'_>,
    authority: &crab_update::lease_receipt::VerifyingKey,
    mk: &crab_update::lease_receipt::VerifyingKey,
    rk: &crab_update::lease_receipt::VerifyingKey,
) -> Result<(), Err> {
    use crab_update::{control::Operation, recovery::Phase};
    persist_recovery_seed(
        parts, j, anchor, plan, image, sequence, epoch, boot, board, signer, endpoint, authority,
        mk, rk,
    )?;
    let mut j = j.clone();
    let mut a = anchor;
    if j.phase() == Phase::BackupDurable {
        routed_grant(
            &j,
            a,
            boot,
            board,
            Operation::RecoveryOwn,
            image,
            signer,
            endpoint,
            authority,
        )?;
        (j, a) = routed_advance(
            parts,
            &j,
            a,
            plan,
            boot,
            board,
            Operation::RecoveryOwn,
            Evidence::RecoveryOwned,
            image,
            signer,
            endpoint,
            authority,
        )?;
        println!("TR4_HANDOFF_OWNED rev={}", j.revision());
    }
    if j.phase() == Phase::RecoveryOwned {
        receive_recovery_image(
            parts, &j, a, plan, boot, board, image, signer, endpoint, authority,
        )?;
        routed_grant(
            &j,
            a,
            boot,
            board,
            Operation::RecoveryStage,
            image,
            signer,
            endpoint,
            authority,
        )?;
        (j, a) = routed_advance(
            parts,
            &j,
            a,
            plan,
            boot,
            board,
            Operation::RecoveryStage,
            Evidence::RecoveryReadback(plan.recovery_image()),
            image,
            signer,
            endpoint,
            authority,
        )?;
        println!("TR4_HANDOFF_RECOVERY_STAGED rev={}", j.revision());
    }
    if j.phase() != Phase::RecoveryStaged {
        return Err(Err::State);
    }
    // Re-check the actual temporary image even when resuming an already
    // committed RecoveryStaged phase, rather than trusting a stale record.
    let rec = plan.recovery_image();
    let mut scratch = [0u8; 2048];
    let mut at = 0usize;
    let mut hash = Sha256::new();
    while at < rec.bytes as usize {
        let n = (rec.bytes as usize - at).min(scratch.len());
        parts.all[3].read(at, &mut scratch[..n], 0)?;
        hash.update(&scratch[..n]);
        at += n;
    }
    if <[u8; 32]>::from(hash.finalize()) != rec.sha256 {
        return Err(Err::Integrity);
    }
    routed_grant(
        &j,
        a,
        boot,
        board,
        Operation::SelectRecovery,
        image,
        signer,
        endpoint,
        authority,
    )?;
    parts.current_main()?;
    ok(unsafe { s::esp_ota_set_boot_partition(parts.all[3].0) })?;
    println!("TR4_HANDOFF_RECOVERY_SELECTED");
    std::thread::sleep(std::time::Duration::from_millis(100));
    unsafe { s::esp_restart() };
    Err(Err::State)
}

fn restore_record(parts: &Parts) -> Result<(Anchor, Journal), Err> {
    let a = mirror_load()?;
    let Anchor::Committed { slot, .. } = a else {
        return Err(Err::State);
    };
    let mut bytes = Box::new([0; RECORD_BYTES]);
    parts.all[match slot {
        RecordSlot::A => 5,
        RecordSlot::B => 6,
    }]
    .read(0, bytes.as_mut_slice(), 0)?;
    let j =
        crab_update::recovery_journal::decode_anchored_record(&bytes, a).ok_or(Err::Integrity)?;
    Ok((a, j))
}
fn load_restore_offer() -> Result<LabOffer, Err> {
    let h = nvs_open(false)?;
    let mut n = 0usize;
    ok(unsafe { s::nvs_get_blob(h.0, c"next_plan".as_ptr(), ptr::null_mut(), &mut n) })?;
    if !(1..=8192).contains(&n) {
        return Err(Err::Bounds);
    }
    let mut b = vec![0; n];
    ok(unsafe { s::nvs_get_blob(h.0, c"next_plan".as_ptr(), b.as_mut_ptr().cast(), &mut n) })?;
    if n != b.len() {
        return Err(Err::Integrity);
    }
    let mut input = b.as_slice();
    let offer = LabOffer::read_from(&mut input).map_err(|_| Err::Integrity)?;
    if !input.is_empty() {
        return Err(Err::Integrity);
    }
    Ok(offer)
}
fn restore_boot_floor(j: &Journal) -> Result<u64, Err> {
    let mut h = 0;
    ok(unsafe {
        s::nvs_open_from_partition(
            c"ota_anchor".as_ptr(),
            c"tr4lab".as_ptr(),
            s::nvs_open_mode_t_NVS_READWRITE,
            &mut h,
        )
    })?;
    let h = Nvs(h);
    let mut old = 0;
    ok(unsafe { s::nvs_get_u64(h.0, c"boot".as_ptr(), &mut old) })?;
    if old < j.boot_id() || old == 0 {
        return Err(Err::State);
    }
    let boot = old.checked_add(1).ok_or(Err::State)?;
    ok(unsafe { s::nvs_set_u64(h.0, c"boot".as_ptr(), boot) })?;
    ok(unsafe { s::nvs_commit(h.0) })?;
    let mut actual = 0;
    ok(unsafe { s::nvs_get_u64(h.0, c"boot".as_ptr(), &mut actual) })?;
    if actual != boot {
        return Err(Err::Integrity);
    }
    Ok(boot)
}
// The only allowed mutation here is the local anchor CAS after fresh
// authenticated Current for the exact inactive record. Never erase/program.
struct ReconcileNor<'a> {
    parts: &'a Parts,
}
impl DeviceStorage for ReconcileNor<'_> {
    type Error = Err;
    fn read(&mut self, slot: RecordSlot, at: usize, out: &mut [u8]) -> Result<(), Err> {
        self.parts.all[match slot {
            RecordSlot::A => 5,
            RecordSlot::B => 6,
        }]
        .read(at, out, 0)
    }
    fn erase(&mut self, _: RecordSlot) -> Result<(), Err> {
        Err(Err::Denied)
    }
    fn program(&mut self, _: RecordSlot, _: usize, _: &[u8]) -> Result<(), Err> {
        Err(Err::Denied)
    }
    fn anchor(&mut self) -> Result<Anchor, Err> {
        mirror_load()
    }
    fn compare_anchor(&mut self, old: Anchor, next: Anchor) -> Result<bool, Err> {
        mirror_cas(old, next)
    }
}
#[allow(clippy::too_many_arguments)]
fn restore_reconcile(
    parts: &Parts,
    old: &Journal,
    anchor: Anchor,
    plan: &Plan,
    boot: u64,
    board: &str,
    image: crab_update::recovery::Image,
    signer: &crab_update::control::DeviceSigningKey,
    ep: &crate::transient_tls_probe::Endpoint<'_>,
    authority: &crab_update::lease_receipt::VerifyingKey,
) -> Result<(Journal, Anchor), Err> {
    use crab_update::{
        archive_wire::ArchiveStream,
        control::{self, wire, Operation, Purpose},
    };
    let mut store = Store::new(ReconcileNor { parts });
    let Some((candidate, successor)) = store
        .reconciliation_candidate(plan)
        .map_err(|_| Err::Integrity)?
    else {
        return Ok((old.clone(), anchor));
    };
    let query = |j: &Journal, a: Anchor| -> Result<(control::Request, Vec<u8>), Err> {
        let req = control_request(j, a, boot, board, Operation::Current)?;
        let mut stream = crate::transient_tls_probe::SdkTls::connect(ep).map_err(|_| Err::Io)?;
        wire::send_route(&mut stream, Purpose::Grant, req).map_err(|_| Err::Io)?;
        attest_control(
            &mut stream,
            &mut read_report_request(req, image, None),
            signer,
            None,
        )?;
        stream.finish_write().map_err(|_| Err::Io)?;
        let grant = wire::read_result(&mut stream, control::GRANT_BYTES).map_err(|_| Err::Io)?;
        control::verify_grant(&grant, authority, req).map_err(|_| Err::Denied)?;
        Ok((req, grant))
    };
    // A rejection or lost connection is never evidence for a rollback. Only
    // a positively authenticated old Current allows the old phase to retry.
    match query(&successor, candidate) {
        Ok((req, grant)) => {
            let j = store
                .reconcile_successor(plan, anchor, candidate, authority, boot, req.nonce, &grant)
                .map_err(|_| Err::Integrity)?;
            println!("TR4_CURRENT_RECONCILED rev={}", j.revision());
            Ok((j, candidate))
        }
        Err(_) => {
            query(old, anchor)?;
            Ok((old.clone(), anchor))
        }
    }
}

// Explicit old-main resume; no logic or mapped project is started here.
// A pending transaction cannot silently return to normal offline runtime.
fn pending_old_main() -> Result<bool, Err> {
    use crab_update::recovery::Phase;
    let parts = Parts::discover()?;
    let (_, j) = restore_record(&parts)?;
    match j.phase() {
        Phase::BackupDurable | Phase::RecoveryOwned | Phase::RecoveryStaged => Ok(true),
        Phase::Complete => {
            // Old Complete plus a persisted next offer may mean the host CAS
            // committed but ACK was lost. This case needs old/new negotiation;
            // do not run offline just because the local mirror is Complete.
            let h = nvs_open(false)?;
            let mut n = 0usize;
            let rc =
                unsafe { s::nvs_get_blob(h.0, c"next_plan".as_ptr(), ptr::null_mut(), &mut n) };
            if rc == s::ESP_ERR_NVS_NOT_FOUND {
                Ok(false)
            } else {
                Err(Err::State)
            }
        }
        _ => Err(Err::State),
    }
}
#[allow(clippy::too_many_arguments)]
fn resume_old_main(
    authority: &crab_update::lease_receipt::VerifyingKey,
    bootloader_bytes: u32,
    bootloader_sha: [u8; 32],
    device: &[u8; 32],
    main_key: &[u8; 65],
    rec_key: &[u8; 65],
    ep: &crate::transient_tls_probe::Endpoint<'_>,
) -> Result<(), Err> {
    use crab_update::{
        control::{DeviceSigningKey, Operation},
        local_completion::image_identity,
        preflight::Rights,
        recovery::Phase,
    };
    let _lock = LOCK.lock().map_err(|_| Err::State)?;
    let parts = Parts::discover()?;
    verify_bootloader(bootloader_bytes, bootloader_sha)?;
    parts.current_main()?;
    let (a, j) = restore_record(&parts)?;
    if !matches!(
        j.phase(),
        Phase::BackupDurable | Phase::RecoveryOwned | Phase::RecoveryStaged
    ) {
        return Err(Err::State);
    }
    let old = read_local()?.ok_or(Err::Denied)?;
    let (image, seq, epoch) = image_identity(&old.receipt, authority).map_err(|_| Err::Denied)?;
    if parts.main_hash(image.bytes as usize)? != image.sha256 {
        return Err(Err::Integrity);
    }
    let board = actual_board()?;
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
    let rights = Rights {
        authenticated: true,
        core: true,
        components: true,
    };
    #[cfg(feature = "transient4-compact-plan")]
    let plan = offer
        .authorize(&board, image, seq, epoch, &mk, &rk, rights)
        .map_err(|_| Err::Denied)?;
    #[cfg(not(feature = "transient4-compact-plan"))]
    let plan = offer
        .authorize(&mk, "lab-main", &rk, "lab-recovery", rights)
        .map_err(|_| Err::Denied)?;
    if offer.transaction != j.tx()
        || !j.matches(&plan)
        || plan.board_id() != board
        || !plan.matches_old_main(seq, epoch, &image.sha256)
    {
        return Err(Err::Denied);
    }
    let boot = resume_old_boot_floor(&j, old.checkpoint.boot_floor)?;
    let (j, a) = restore_reconcile(
        &parts, &j, a, &plan, boot, &board, image, &signer, ep, authority,
    )?;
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
    println!("TR4_A_RESUME rev={} boot={}", j.revision(), boot);
    handoff_after_backup(
        &parts, &j, a, &plan, image, seq, epoch, boot, &board, &signer, ep, authority, &mk, &rk,
    )
}
fn resume_old_boot_floor(j: &Journal, floor: u64) -> Result<u64, Err> {
    let mut h = 0;
    ok(unsafe {
        s::nvs_open_from_partition(
            c"ota_anchor".as_ptr(),
            c"tr4lab".as_ptr(),
            s::nvs_open_mode_t_NVS_READWRITE,
            &mut h,
        )
    })?;
    let h = Nvs(h);
    let mut old = 0;
    let rc = unsafe { s::nvs_get_u64(h.0, c"boot".as_ptr(), &mut old) };
    if rc != s::ESP_OK && rc != s::ESP_ERR_NVS_NOT_FOUND {
        return Err(Err::Integrity);
    }
    if rc == s::ESP_ERR_NVS_NOT_FOUND && j.phase() != crab_update::recovery::Phase::BackupDurable {
        return Err(Err::State);
    }
    let boot = old
        .max(floor)
        .max(j.boot_id())
        .checked_add(1)
        .ok_or(Err::State)?;
    ok(unsafe { s::nvs_set_u64(h.0, c"boot".as_ptr(), boot) })?;
    ok(unsafe { s::nvs_commit(h.0) })?;
    let mut actual = 0;
    ok(unsafe { s::nvs_get_u64(h.0, c"boot".as_ptr(), &mut actual) })?;
    if actual != boot {
        return Err(Err::Integrity);
    }
    Ok(boot)
}
