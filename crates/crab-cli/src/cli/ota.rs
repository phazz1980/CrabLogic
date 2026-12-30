//! Explicit signed core-only operation. Never opens a legacy command link.
use crab_update_host::{
    desktop_ota,
    transient_authority::live::{ImageTransfer, LiveEvent, LiveOutcome},
    upload_route::{self, Compatibility, Route},
};
use std::{
    path::Path,
    process::ExitCode,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

fn permitted(route: Route, resume: bool) -> bool {
    matches!(
        (route, resume),
        (Route::Transient4, false) | (Route::ResumeExisting, true)
    )
}

pub(crate) fn run(config: &Path, resume: bool) -> ExitCode {
    let fail = |message: String| {
        eprintln!("Ошибка OTA: {message}");
        ExitCode::FAILURE
    };
    let board_id = if resume {
        // Recovery C and an interrupted old main may not answer a normal
        // probe. The host checks the existing durable transaction instead.
        match desktop_ota::configured_board_id(config) {
            Ok(id) => id,
            Err(e) => return fail(e),
        }
    } else {
        println!("OTA: ожидается первый защищённый опрос платы и проверка текущего ядра");
        let (inventory, evidence) = match desktop_ota::probe_transient_remote(config, false) {
            Ok(probe) => probe,
            Err(e) => return fail(e),
        };
        let sizes = match desktop_ota::package_sizes(config) {
            Ok(sizes) => sizes,
            Err(e) => return fail(e),
        };
        let route = upload_route::select(
            Compatibility::MissingRequiredCapability,
            Some(&inventory),
            Some(evidence),
            sizes,
        );
        if !permitted(route, false) {
            return fail(format!(
                "Маршрут {route:?} не разрешён для нового обновления"
            ));
        }
        println!("OTA: текущее ядро проверено, ожидается второй опрос для начала передачи");
        inventory.board_id
    };
    let cancel = AtomicBool::new(false);
    let recovery = AtomicUsize::new(usize::MAX);
    let main = AtomicUsize::new(usize::MAX);
    let events = |event| match event {
        LiveEvent::WaitingForBoard => println!("Ожидание защищённого подключения контроллера"),
        LiveEvent::Negotiating => println!("Согласование обновления с контроллером"),
        LiveEvent::ImageSent { image, sent, total } => {
            let (label, last) = match image {
                ImageTransfer::Recovery => ("Временное ядро", &recovery),
                ImageTransfer::Main => ("Основное ядро", &main),
            };
            let percent = (sent as u128 * 100 / total.max(1) as u128) as usize;
            if last.swap(percent, Ordering::Relaxed) != percent {
                println!("{label}, отправлено {sent}/{total} байт");
            }
        }
        LiveEvent::DurableProgress(p) => {
            println!("Состояние {:?}, ревизия {}", p.phase, p.revision)
        }
        LiveEvent::SessionDenied(kind) => {
            eprintln!("OTA: сеанс отклонён ({kind:?}), ожидание продолжается")
        }
    };
    let result = if resume {
        desktop_ota::run_existing_transient(config, &board_id, events, &cancel)
    } else {
        desktop_ota::run_transient_remote(config, &board_id, events, &cancel)
    };
    match result {
        Ok(LiveOutcome::ReceiptSent) => {}
        Ok(_) => {
            return fail("Транзакция не завершена, сохранено состояние для продолжения".into())
        }
        Err(e) => return fail(e),
    }
    println!("OTA: получена квитанция, ожидается заключительный опрос нового ядра");
    match desktop_ota::probe_transient_remote(config, true) {
        Ok((after, _))
            if after.board_id == board_id
                && !after.transaction_active
                && after.transaction.is_none() =>
        {
            println!("Новое ядро подтверждено. Прежняя логика восстановлена.");
            ExitCode::SUCCESS
        }
        Ok(_) => fail("Нет подтверждения завершения транзакции".into()),
        Err(e) => fail(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_only_mode_never_uses_other_routes() {
        for route in [
            Route::LogicOnly,
            Route::DirectAb,
            Route::InitialUsbSetup,
            Route::Reject,
        ] {
            assert!(!permitted(route, false));
            assert!(!permitted(route, true));
        }
        assert!(permitted(Route::Transient4, false));
        assert!(!permitted(Route::Transient4, true));
        assert!(permitted(Route::ResumeExisting, true));
        assert!(!permitted(Route::ResumeExisting, false));
    }
}
