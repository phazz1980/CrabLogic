use super::*;

/// All sheets publish through a single Sparkplug node: a name must identify just one publisher.
pub(super) fn check_metric_names(
    logic: &Logic,
    defs: &[Option<&BlockDef>],
    layout: Option<&Layout>,
    report: &mut Report,
) {
    let mut owners = HashMap::new();
    for (block, def) in logic.blocks.iter().zip(defs) {
        if block.kind != "sparkplug_metric" {
            continue;
        }
        let Some(param) = def.and_then(|d| d.param("name")) else {
            continue;
        };
        let Some(ParamValue::Text(name)) = block.params.get("name").or(param.default.as_ref())
        else {
            continue;
        };
        if name.is_empty() || name.len() > 32 {
            continue; // The module generator reports invalid lengths.
        }
        // Mirror the current master's name_of() for a 32-byte name ending in U+FFFD.
        // Valid shorter names are otherwise compared as-is, including case and whitespace.
        let name = if name.len() == 32 {
            name.strip_suffix('\u{fffd}').unwrap_or(name)
        } else {
            name
        };
        let id = block.id.as_str();
        match owners.entry(name) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(id);
            }
            std::collections::hash_map::Entry::Occupied(entry) => report.block_error(
                DiagKind::SparkplugMetricName,
                id,
                format!(
                    "имя метрики Sparkplug «{name}» повторяется: {} и {}. Задайте разные имена в свойствах блоков.",
                    block_label(entry.get(), layout),
                    block_label(id, layout),
                ),
            ),
        }
    }
}

fn block_label(id: &str, layout: Option<&Layout>) -> String {
    let Some(layout) = layout else {
        return format!("блок «{id}»");
    };
    let sheet = layout.blocks.get(id).map_or(1, |p| p.sheet);
    let name = layout.sheet(sheet).map(|s| s.name.as_str()).unwrap_or("");
    if name.is_empty() {
        format!("блок «{id}» (лист {sheet})")
    } else {
        format!("блок «{id}» (лист {sheet} «{name}»)")
    }
}
