// Appended only to the explicit ControlLab isolated image.
// No production command is exposed. Actual verified synthetic runtime has
// already quiesced and released its mapped module/project owners.
fn control_current_lab(
    key: &crab_update::lease_receipt::VerifyingKey,
    bootloader_bytes: u32,
    bootloader_sha: [u8; 32],
    device_key: &[u8; 32],
    endpoint: &crate::transient_tls_probe::Endpoint<'_>,
    next_run: impl FnOnce(
        &Parts,
        &crab_update::local_completion::LocalRecord,
        &Journal,
        Target,
        MainObservation,
        &[u8],
        &crab_update::control::DeviceSigningKey,
        &crate::transient_tls_probe::Endpoint<'_>,
    ) -> Result<(), Err>,
) -> Result<(), Err> {
    use crab_update::{
        archive_wire::ArchiveStream,
        control::{self, wire, AuthenticatedDevice, DeviceSigningKey, Operation, Request},
        local_completion::{
            image_identity, verify_local, LocalCheckpoint, LocalRecord, RECEIPT_BYTES,
        },
        preflight::{OtaState, Rights, Slot},
    };
    let _lock = LOCK.lock().map_err(|_| Err::State)?;
    let parts = Parts::discover()?;
    verify_bootloader(bootloader_bytes, bootloader_sha)?;
    parts.current_main()?;
    let prior = read_local()?.ok_or(Err::Unprovisioned)?;
    if mirror_load()? != prior.checkpoint.anchor {
        return Err(Err::Integrity);
    }
    let Anchor::Committed { slot, .. } = prior.checkpoint.anchor else {
        return Err(Err::State);
    };
    let mut raw = Box::new([0; RECORD_BYTES]);
    parts.all[match slot {
        RecordSlot::A => 5,
        RecordSlot::B => 6,
    }]
    .read(0, raw.as_mut_slice(), 0)?;
    let j = crab_update::recovery_journal::decode_anchored_record(&raw, prior.checkpoint.anchor)
        .ok_or(Err::Integrity)?;
    drop(raw);
    let (image, sequence, security_epoch) =
        image_identity(&prior.receipt, key).map_err(|_| Err::Denied)?;
    let board = actual_board()?;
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
    let measured = parts.main_hash(image.bytes as usize)?;
    let obs = MainObservation {
        tx: j.tx(),
        revision: j.revision(),
        running: Slot::A,
        active_selected: Some(Slot::A),
        ota_state: OtaState::Valid,
        healthy: true,
        sha256: measured,
        boot_id: prior.checkpoint.boot_floor,
        sequence,
        security_epoch,
        backup: None,
    };
    let header = parts.header()?;
    verify_local(
        &prior.receipt,
        key,
        &board,
        &j,
        prior.checkpoint,
        target,
        obs,
        image.bytes,
        &header,
    )
    .map_err(|_| Err::Denied)?;
    let mut nonce = [0u8; 32];
    unsafe {
        s::esp_fill_random(nonce.as_mut_ptr().cast(), nonce.len());
    }
    if nonce == [0; 32] {
        return Err(Err::Integrity);
    }
    let request = Request {
        op: Operation::Current,
        anchor: prior.checkpoint.anchor,
        tx_id: j.tx().id,
        plan_binding: j.binding(),
        board_hash: Sha256::digest(board.as_bytes()).into(),
        boot_id: obs.boot_id,
        nonce,
        journal_boot_id: j.boot_id(),
    };
    let mut report = AuthenticatedDevice {
        request,
        device_key_hash: [0; 32],
        signature: [0; 64],
        image: crab_update::recovery::Image {
            bytes: image.bytes,
            sha256: measured,
        },
        running: Slot::A,
        selected: Slot::A,
        confirmed: true,
        maintenance: true,
        rights: Rights {
            authenticated: true,
            core: true,
            components: true,
        },
        prepared: None,
    };
    let signer = DeviceSigningKey::from_slice(device_key).map_err(|_| Err::Denied)?;
    if signer.verifying_key() == key {
        return Err(Err::Denied);
    }
    let mut stream = crate::transient_tls_probe::SdkTls::connect(endpoint).map_err(|_| Err::Io)?;
    #[cfg(feature = "transient4-live-route")]
    wire::send_route(&mut stream, control::Purpose::Completion, request).map_err(|_| Err::Io)?;
    #[cfg(not(feature = "transient4-live-route"))]
    wire::send_request(&mut stream, request).map_err(|_| Err::Io)?;
    let (challenge, next) = wire::read_challenge(&mut stream).map_err(|_| Err::Io)?;
    if next {
        return Err(Err::Denied);
    }
    control::sign_report(&mut report, challenge, &signer).map_err(|_| Err::Denied)?;
    wire::send_report(&mut stream, &report, challenge, None).map_err(|_| Err::Io)?;
    stream.finish_write().map_err(|_| Err::Io)?;
    let receipt: [u8; RECEIPT_BYTES] = wire::read_result(&mut stream, RECEIPT_BYTES)
        .map_err(|_| Err::Io)?
        .try_into()
        .map_err(|_| Err::Integrity)?;
    // Compare the entire Current header including fresh device nonce. Then
    // verify the independent authority signature and actual physical image.
    let mut expected = request.payload().map_err(|_| Err::State)?;
    expected[..8].copy_from_slice(b"TR4CMP1\0");
    if receipt[..expected.len()] != expected
        || image_identity(&receipt, key).map_err(|_| Err::Denied)?
            != (image, sequence, security_epoch)
    {
        return Err(Err::Denied);
    }
    let next = LocalRecord {
        checkpoint: LocalCheckpoint {
            anchor: request.anchor,
            receipt_sha256: Sha256::digest(receipt).into(),
            boot_floor: request.boot_id,
        },
        receipt,
    };
    verify_local(
        &next.receipt,
        key,
        &board,
        &j,
        next.checkpoint,
        target,
        obs,
        image.bytes,
        &header,
    )
    .map_err(|_| Err::Denied)?;
    write_local(Some(&prior), &next)?;
    println!(
        "TR4_CONTROL_DEVICE_OK boot={} revision={} image_bytes={}",
        request.boot_id,
        j.revision(),
        image.bytes
    );
    next_run(&parts, &next, &j, target, obs, &header, &signer, endpoint)
}
