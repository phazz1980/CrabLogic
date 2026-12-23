//! The diagnostics window of the debug link: the cycle and memory figures of the board as rows
//! the front end only has to draw (`specs/tauri-debug-windows`). Texts are made here, as the
//! egui editor does, so both editors tell the same.

use crab_debug::protocol::{MasterMemory, Stats};
use serde::Serialize;

/// Stack left below this many bytes is shown as a warning.
const STACK_WARN: u32 = 512;

/// One line of the figures table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiagRow {
    pub label: String,
    pub value: String,
    pub hint: Option<String>,
    /// Shown in the warning colour.
    pub warn: bool,
}

/// Cycle time of one sheet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiagSheet {
    pub sheet: u32,
    pub last: String,
    pub max: String,
}

/// What one module takes from the heap, in KB.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiagModule {
    pub name: String,
    pub mem: String,
    pub code: String,
    pub wasm: String,
    /// «ускорен» / «без ускорения»; none for a master that does not tell.
    pub mode: Option<String>,
}

/// Stack of a task never touched since the start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiagStack {
    pub task: String,
    pub left: u32,
    pub warn: bool,
}

/// Everything the diagnostics window shows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DiagInfo {
    pub master_version: Option<String>,
    pub baud_rate: Option<u32>,
    /// Time since boot as a display string; no session clock or JS numeric conversion.
    pub uptime: Option<String>,
    pub rows: Vec<DiagRow>,
    pub sheets: Vec<DiagSheet>,
    pub modules: Vec<DiagModule>,
    pub stacks: Vec<DiagStack>,
}

fn us(v: u32) -> String {
    format!("{v} мкс")
}

fn kb(v: u32) -> String {
    format!("{:.1} КБ", f64::from(v) / 1024.0)
}

fn row(label: &str, value: String) -> DiagRow {
    DiagRow {
        label: label.to_owned(),
        value,
        hint: None,
        warn: false,
    }
}

fn hinted(label: &str, value: String, hint: &str) -> DiagRow {
    DiagRow {
        hint: Some(hint.to_owned()),
        ..row(label, value)
    }
}

/// The figures of the last report of the board.
pub fn diag_of(s: &Stats) -> DiagInfo {
    let mut rows = vec![
        row("Цикл, последний", us(s.last_us)),
        row("Цикл, средний", us(s.avg_us)),
        row("Цикл, максимальный", us(s.max_us)),
    ];
    if let Some(bg) = &s.background {
        rows.push(hinted(
            "Ядро 0, проход последний",
            us(bg.last_us),
            "Фоновая задача: сеть и платы с признаком «фоновая»",
        ));
        rows.push(row("Ядро 0, проход максимальный", us(bg.max_us)));
    }
    rows.push(hinted(
        "Период loop(), макс",
        us(s.period_max_us),
        "Время между запусками loop(): схема, отладка и система",
    ));
    rows.push(row("Циклов за 0,5 с", s.cycles.to_string()));
    if s.bus_lost > 0 {
        rows.push(hinted(
            "Потеряно сообщений шины",
            s.bus_lost.to_string(),
            "Очередь модуля переполнилась, самое старое сообщение выброшено",
        ));
    }
    if let Some(c) = &s.cycle {
        rows.push(row("Период цикла (цель)", us(c.period_us)));
        rows.push(hinted(
            "Пауза между шагами, макс",
            us(c.gap_us),
            "Самая долгая пауза между запусками шагов листов с последнего сброса",
        ));
        rows.push(row("Шагов с сброса", c.steps.to_string()));
        rows.push(DiagRow {
            warn: c.over > 0,
            ..hinted(
                "Переполнения цикла",
                c.over.to_string(),
                "Шаг не уложился в период: увеличьте период цикла в настройках проекта",
            )
        });
        rows.push(hinted(
            "Опоздание > 50 / > 100 мкс",
            format!("{} / {}", c.late50, c.late100),
            "Сколько шагов начались позже срока больше чем на 50 и на 100 мкс",
        ));
    }
    if s.free_heap > 0 {
        rows.push(row(
            "Свободная память",
            format!("{} КБ", s.free_heap / 1024),
        ));
    }
    let (modules, stacks) = match &s.memory {
        Some(m) => {
            rows.push(row("Наибольший свободный блок", kb(m.largest)));
            rows.push(row("Минимум памяти с запуска", kb(m.min_free)));
            memory_tables(m)
        }
        None => (Vec::new(), Vec::new()),
    };
    DiagInfo {
        master_version: None,
        baud_rate: None,
        uptime: None,
        rows,
        sheets: s
            .sheets
            .iter()
            .map(|sh| DiagSheet {
                sheet: sh.sheet,
                last: us(sh.last_us),
                max: us(sh.max_us),
            })
            .collect(),
        modules,
        stacks,
    }
}

/// A board-level clock is still useful when no project or module timings are available.
pub fn report(stats: Option<&Stats>, uptime_ms: Option<u64>) -> Option<DiagInfo> {
    if stats.is_none() && uptime_ms.is_none() {
        return None;
    }
    let mut info = stats.map(diag_of).unwrap_or_default();
    info.uptime = uptime_ms.map(format_uptime);
    Some(info)
}

/// Board reset diagnostics remain available when all modules are stopped.
pub fn report_with_reset(
    stats: Option<&Stats>,
    uptime_ms: Option<u64>,
    reason: Option<&str>,
    bad: Option<u32>,
    trip: Option<&str>,
) -> Option<DiagInfo> {
    let info = report(stats, uptime_ms);
    if reason.is_none() && bad.is_none() && trip.is_none() {
        return info;
    }
    let mut info = info.unwrap_or_default();
    let mut rows = Vec::new();
    if let Some(reason) = reason {
        let title = match reason {
            "poweron" => "Включение питания",
            "pin" => "Внешний сброс",
            "software" => "Программный сброс",
            "panic" => "Авария программы",
            "int_wdt" => "Сторож прерываний",
            "task_wdt" => "Сторож задачи",
            "wdt" => "Сторожевой таймер",
            "brownout" => "Просадка питания",
            "deepsleep" => "Выход из глубокого сна",
            _ => "Другая причина",
        };
        rows.push(DiagRow {
            warn: matches!(
                reason,
                "panic" | "int_wdt" | "task_wdt" | "wdt" | "brownout"
            ),
            ..hinted(
                "Причина перезапуска",
                format!("{title} ({reason})"),
                "Причина последнего сброса, сообщённая мастером",
            )
        });
    }
    if let Some(bad) = bad {
        rows.push(DiagRow {
            warn: bad > 0,
            ..row("Аварийных перезапусков подряд", bad.to_string())
        });
    }
    if let Some(trip) = trip {
        let value = trip
            .strip_prefix("scan:")
            .and_then(|ms| ms.parse::<u32>().ok())
            .map_or_else(|| trip.to_owned(), |ms| format!("Превышено {ms} мс"));
        rows.push(DiagRow {
            warn: true,
            ..hinted(
                "Сторож шага",
                value,
                "Сброс после превышения предельного времени шага",
            )
        });
    }
    info.rows.splice(0..0, rows);
    Some(info)
}

fn format_uptime(ms: u64) -> String {
    let seconds = ms / 1000;
    let days = seconds / 86_400;
    let hours = (seconds / 3_600) % 24;
    let minutes = (seconds / 60) % 60;
    let seconds = seconds % 60;
    if days == 0 {
        format!("{hours:02}:{minutes:02}:{seconds:02}")
    } else {
        format!("{days} д {hours:02}:{minutes:02}:{seconds:02}")
    }
}

fn memory_tables(m: &MasterMemory) -> (Vec<DiagModule>, Vec<DiagStack>) {
    let modules = m
        .modules
        .iter()
        .map(|module| DiagModule {
            name: module.name.clone(),
            mem: format!("{:.1}", f64::from(module.mem) / 1024.0),
            code: format!("{:.1}", f64::from(module.code) / 1024.0),
            wasm: format!("{:.1}", f64::from(module.wasm) / 1024.0),
            mode: module.accelerated.map(|fast| {
                if fast {
                    "ускорен"
                } else {
                    "без ускорения"
                }
                .to_owned()
            }),
        })
        .collect();
    let stacks = m
        .stacks
        .iter()
        .map(|(task, left)| DiagStack {
            task: task.clone(),
            left: *left,
            warn: *left < STACK_WARN,
        })
        .collect();
    (modules, stacks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crab_debug::protocol::{BackgroundStats, CycleStats, ModuleMemory, SheetStats};

    #[test]
    fn reset_report_without_module_stats() {
        let report =
            report_with_reset(None, None, Some("panic"), Some(3), Some("scan:200")).unwrap();
        assert_eq!(report.rows[0].value, "Авария программы (panic)");
        assert_eq!(report.rows[1].value, "3");
        assert_eq!(report.rows[2].value, "Превышено 200 мс");
    }

    fn stats() -> Stats {
        Stats {
            cycles: 50,
            last_us: 40,
            max_us: 90,
            avg_us: 45,
            period_max_us: 10_200,
            ..Stats::default()
        }
    }

    fn find<'a>(info: &'a DiagInfo, label: &str) -> Option<&'a DiagRow> {
        info.rows.iter().find(|r| r.label == label)
    }

    #[test]
    fn reports_boot_time_without_cycle_stats_and_handles_long_runs() {
        assert!(report(None, None).is_none());
        assert_eq!(report(Some(&stats()), None).unwrap().uptime, None);
        for (ms, expected) in [
            (0, "00:00:00"),
            (999, "00:00:00"),
            (3_602_999, "01:00:02"),
            (86_400_000, "1 д 00:00:00"),
            (u64::from(u32::MAX) + 1, "49 д 17:02:47"),
            (8_640_012_345, "100 д 00:00:12"),
        ] {
            let report = report(None, Some(ms)).unwrap();
            assert_eq!(report.uptime.as_deref(), Some(expected));
            assert!(report.rows.is_empty());
        }
    }

    #[test]
    fn basic_rows_come_in_the_egui_order() {
        let info = diag_of(&stats());
        let labels: Vec<&str> = info.rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Цикл, последний",
                "Цикл, средний",
                "Цикл, максимальный",
                "Период loop(), макс",
                "Циклов за 0,5 с"
            ]
        );
        assert_eq!(info.rows[2].value, "90 мкс");
    }

    #[test]
    fn optional_rows_appear_only_when_the_board_tells() {
        let mut s = stats();
        s.bus_lost = 3;
        s.free_heap = 100_352;
        s.background = Some(BackgroundStats {
            last_us: 7,
            max_us: 9,
        });
        let info = diag_of(&s);
        assert_eq!(find(&info, "Потеряно сообщений шины").unwrap().value, "3");
        assert_eq!(find(&info, "Свободная память").unwrap().value, "98 КБ");
        assert_eq!(
            find(&info, "Ядро 0, проход максимальный").unwrap().value,
            "9 мкс"
        );
        assert!(find(&diag_of(&stats()), "Свободная память").is_none());
    }

    #[test]
    fn cycle_overruns_are_a_warning_only_when_there_are_some() {
        let mut s = stats();
        s.cycle = Some(CycleStats {
            period_us: 10_000,
            steps: 5,
            gap_us: 10_300,
            over: 0,
            late50: 2,
            late100: 1,
        });
        assert!(!find(&diag_of(&s), "Переполнения цикла").unwrap().warn);
        s.cycle.as_mut().unwrap().over = 4;
        let info = diag_of(&s);
        let over = find(&info, "Переполнения цикла").unwrap();
        assert!(over.warn);
        assert_eq!(over.value, "4");
        assert_eq!(
            find(&info, "Опоздание > 50 / > 100 мкс").unwrap().value,
            "2 / 1"
        );
    }

    #[test]
    fn memory_gives_tables_and_stack_warning_below_512_bytes() {
        let mut s = stats();
        s.sheets = vec![SheetStats {
            sheet: 1,
            last_us: 30,
            max_us: 60,
        }];
        s.memory = Some(MasterMemory {
            largest: 98_304,
            min_free: 97_280,
            stacks: vec![("loop".into(), 2048), ("wdt".into(), 100)],
            modules: vec![ModuleMemory {
                name: "sheet1".into(),
                mem: 2048,
                code: 11_264,
                wasm: 4096,
                accelerated: Some(true),
            }],
        });
        let info = diag_of(&s);
        assert_eq!(
            find(&info, "Наибольший свободный блок").unwrap().value,
            "96.0 КБ"
        );
        assert_eq!(info.sheets[0].max, "60 мкс");
        assert_eq!(info.modules[0].mode.as_deref(), Some("ускорен"));
        assert_eq!(info.modules[0].code, "11.0");
        assert!(!info.stacks[0].warn);
        assert!(info.stacks[1].warn);
    }
}
