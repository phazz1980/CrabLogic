use super::*;

/// Valid link between two known blocks.
#[derive(Debug, Clone, Copy)]
pub(super) struct Edge {
    /// Index in [`Logic::links`]; `None` for the implicit order of variable writes
    /// before reads.
    pub(super) link: Option<usize>,
    pub(super) from: usize,
    pub(super) to: usize,
    /// From a «выполнить после» link: never taken for a feedback through memory.
    pub(super) order: bool,
}

/// Resolves link ends to blocks and ports.
pub(super) struct Resolver<'a, 'l> {
    pub(super) logic: &'l Logic,
    pub(super) defs: &'l [Option<&'a BlockDef>],
    /// Ids of blocks with a known definition.
    pub(super) index: HashMap<&'l str, usize>,
}

impl<'a> Resolver<'a, '_> {
    /// Returns the block index and port of one link end, or reports why it is invalid.
    pub(super) fn end(
        &self,
        r: &PortRef,
        is_input: bool,
        link: usize,
        what: &str,
        report: &mut Report,
    ) -> Option<(usize, &'a PortDef)> {
        let Some(&bi) = self.index.get(r.block.as_str()) else {
            // A known id with an unknown type was already reported with the block.
            if self.logic.block(&r.block).is_none() {
                report.link_error(
                    DiagKind::LinkEnds,
                    link,
                    format!(
                        "{what}: нет блока «{}» (веб-виджет мог быть удалён в конструкторе)",
                        r.block
                    ),
                );
            }
            return None;
        };
        let def = self.defs[bi]?;
        let (port, wrong) = if is_input {
            (def.input(&r.port), def.output(&r.port))
        } else {
            (def.output(&r.port), def.input(&r.port))
        };
        let params = &self.logic.blocks[bi].params;
        let msg = match (port, wrong) {
            (Some(p), _) if !def.enabled(p.when.as_deref(), params).unwrap_or(true) => format!(
                "{what}: порт «{r}» отключён параметрами блока ({})",
                p.when.as_deref().unwrap_or_default()
            ),
            (Some(p), _) => return Some((bi, p)),
            (None, Some(_)) if is_input => {
                format!("{what}: «{r}» — это выход, а связь должна вести во вход")
            }
            (None, Some(_)) => {
                format!("{what}: «{r}» — это вход, а связь должна начинаться с выхода")
            }
            (None, None) => format!(
                "{what}: у блока «{}» ({}) нет порта «{}»",
                r.block, def.info.kind, r.port
            ),
        };
        report.link_error(DiagKind::LinkEnds, link, msg);
        None
    }
}

/// Checks link ends, directions, types and duplicate sources. Returns valid edges.
pub(super) fn check_links(
    logic: &Logic,
    defs: &[Option<&BlockDef>],
    report: &mut Report,
) -> Vec<Edge> {
    let index = logic
        .blocks
        .iter()
        .enumerate()
        .filter(|(i, _)| defs[*i].is_some())
        .map(|(i, b)| (b.id.as_str(), i))
        .collect();
    let resolver = Resolver { logic, defs, index };
    let mut sources: HashMap<(usize, &str), usize> = HashMap::new();
    let mut edges = Vec::new();

    for (li, link) in logic.links.iter().enumerate() {
        let Link { from, to } = link;
        let what = format!("связь {from} → {to}");
        let src = resolver.end(from, false, li, &what, report);
        let dst = resolver.end(to, true, li, &what, report);
        let (Some((fi, fp)), Some((ti, tp))) = (src, dst) else {
            continue;
        };
        if !fp.ty.can_feed(tp.ty) {
            report.link_error(
                DiagKind::LinkType,
                li,
                format!(
                    "{what}: тип выхода {} не подходит ко входу {}",
                    type_name(fp.ty),
                    type_name(tp.ty)
                ),
            );
            continue;
        }
        if let Some(prev) = sources.insert((ti, to.port.as_str()), li) {
            let prev_from = &logic.links[prev].from;
            report.link_error(
                DiagKind::InputBusy,
                li,
                format!("{what}: на вход «{to}» уже подан «{prev_from}»"),
            );
            continue;
        }
        edges.push(Edge {
            link: Some(li),
            from: fi,
            to: ti,
            order: false,
        });
    }
    edges
}

/// Checks variable declarations and the blocks that access them. Returns implicit
/// edges "write before read" for the execution order.
pub(super) fn check_vars(
    logic: &Logic,
    defs: &[Option<&BlockDef>],
    report: &mut Report,
) -> Vec<Edge> {
    let mut names = HashMap::new();
    let mut storages = HashMap::new();
    for var in &logic.vars {
        let name = var.name.as_str();
        if !crate::vars::is_valid_var_name(name) {
            report.push(
                DiagKind::VariableName,
                Severity::Error,
                None,
                None,
                format!("недопустимое имя переменной «{name}»"),
            );
        }
        if names.insert(name, ()).is_some() {
            report.push(
                DiagKind::VariableName,
                Severity::Error,
                None,
                None,
                format!("переменная «{name}» объявлена дважды"),
            );
        }
        let storage = crate::vars::storage_name(name);
        if let Some(other) = storages
            .insert(storage.clone(), name)
            .filter(|&o| o != name)
        {
            report.push(DiagKind::VariableName,
                Severity::Error,
                None,
                None,
                format!("у переменных «{other}» и «{name}» совпало имя в скетче {storage}: переименуйте одну"),
            );
        }
        if var.init.as_ref().is_some_and(|v| !var.ty.accepts(v)) {
            report.push(
                DiagKind::VariableType,
                Severity::Error,
                None,
                None,
                format!(
                    "начальное значение переменной «{name}» не подходит к типу {}",
                    var.ty.name()
                ),
            );
        }
    }

    let mut writers: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut readers: Vec<(&str, usize)> = Vec::new();
    for (i, block) in logic.blocks.iter().enumerate() {
        if defs[i].is_none() {
            continue;
        }
        let Some(name) = block.var_name() else {
            continue;
        };
        if logic.var(name).is_none() {
            report.block_error(
                DiagKind::VariableLink,
                &block.id,
                format!("блок «{}»: нет переменной «{name}»", block.id),
            );
            continue;
        }
        if block.kind == crate::vars::VAR_SET {
            writers.entry(name).or_default().push(i);
        } else {
            readers.push((name, i));
        }
    }
    let conditional = |i: usize| {
        logic.blocks[i].write_on_change() || defs[i].is_some_and(|d| d.input("en").is_some())
    };
    // Iterate declarations, not the hash map, to keep diagnostics deterministic.
    for (i, block) in logic.blocks.iter().enumerate() {
        let Some(name) = block.var_name() else {
            continue;
        };
        let Some(group) = writers.get(name) else {
            continue;
        };
        if block.kind != crate::vars::VAR_SET
            || defs[i].is_none()
            || group.len() < 2
            || conditional(i)
        {
            continue;
        }
        let first = group[0];
        if i == first && !group.iter().copied().any(conditional) {
            // Keep the conventional error on subsequent blocks for wholly unconditional groups.
            continue;
        }
        let other = if i == first { group[1] } else { first };
        report.block_error(
            DiagKind::VariableWriters,
            &block.id,
            format!(
                "переменная «{name}» уже записывается блоком «{}»: для нескольких записей включите детектор изменения или вход en у каждого блока записи",
                logic.blocks[other].id
            ),
        );
    }
    for var in &logic.vars {
        let used = logic.blocks.iter().any(|b| {
            b.var_name() == Some(var.name.as_str()) || b.bound.values().any(|v| *v == var.name)
        });
        if !used {
            report.push(
                DiagKind::VariableUnused,
                Severity::Warning,
                None,
                None,
                format!("переменная «{}» не используется", var.name),
            );
        }
    }
    readers
        .into_iter()
        .flat_map(|(name, to)| {
            writers
                .get(name)
                .into_iter()
                .flatten()
                .map(move |&from| Edge {
                    link: None,
                    from,
                    to,
                    order: false,
                })
        })
        .collect()
}

pub(super) fn check_layout(logic: &Logic, layout: &Layout, report: &mut Report) {
    for id in layout.blocks.keys() {
        if logic.block(id).is_none() {
            report.push(
                DiagKind::LayoutOrphan,
                Severity::Warning,
                None,
                None,
                format!("в разметке проекта есть координаты несуществующего блока «{id}»"),
            );
        }
    }
}

/// Copies of tags: the tag must exist, be no copy itself, have the same type and a
/// board pin. Returns edges "tag before the copy" for copies of inputs, so that the
/// copy gives the value read in the same scan.
pub(super) fn check_tags(
    logic: &Logic,
    defs: &[Option<&BlockDef>],
    report: &mut Report,
) -> Vec<Edge> {
    let mut edges = Vec::new();
    for (i, block) in logic.blocks.iter().enumerate() {
        let Some(tag) = &block.tag else { continue };
        let id = block.id.as_str();
        let target = logic.blocks.iter().position(|b| b.id == *tag);
        let problem = match target.map(|t| (t, &logic.blocks[t])) {
            None => Some(format!("копия «{id}»: нет тега «{tag}»")),
            Some((_, t)) if t.tag.is_some() => {
                Some(format!("копия «{id}»: «{tag}» сам копия, ссылаться надо на тег"))
            }
            Some((_, t)) if t.kind != block.kind => Some(format!(
                "копия «{id}»: тип «{}» не совпадает с типом тега «{tag}» («{}»)",
                block.kind, t.kind
            )),
            Some((t, tb))
                if !crate::project::is_web_kind(&tb.kind)
                    && !defs[t].is_some_and(|d| d.params.iter().any(|p| p.kind == ParamKind::Pin)) =>
            {
                Some(format!("копия «{id}»: у «{tag}» нет вывода платы, копировать можно только входы и выходы"))
            }
            Some((t, _)) => {
                if defs[i].is_some_and(|d| !d.outputs.is_empty()) {
                    edges.push(Edge {
                        link: None,
                        from: t,
                        to: i,
                        order: false,
                    });
                }
                None
            }
        };
        if let Some(message) = problem {
            report.block_error(DiagKind::Tag, id, message);
        }
    }
    edges
}

/// «Выполнить после» links as edges; a link naming a missing block is an error.
pub(super) fn check_order(logic: &Logic, report: &mut Report) -> Vec<Edge> {
    let index = |id: &str| logic.blocks.iter().position(|b| b.id == id);
    let mut edges = Vec::new();
    for o in &logic.order {
        match (index(&o.before), index(&o.after)) {
            (Some(from), Some(to)) => edges.push(Edge {
                link: None,
                from,
                to,
                order: true,
            }),
            _ => {
                let missing = if index(&o.before).is_none() {
                    &o.before
                } else {
                    &o.after
                };
                report.push(
                    DiagKind::LinkEnds,
                    Severity::Error,
                    None,
                    None,
                    format!(
                        "«{}» выполнить после «{}»: нет блока «{missing}»",
                        o.after, o.before
                    ),
                );
            }
        }
    }
    edges
}

/// Builds the execution order. Feedback loops are allowed only through a block with
/// memory: links into such blocks inside a loop take the previous scan's value.
pub(super) fn order_blocks(
    logic: &Logic,
    defs: &[Option<&BlockDef>],
    edges: &[Edge],
    report: &mut Report,
) {
    let n = logic.blocks.len();
    let has_memory = |i: usize| defs[i].is_some_and(|d| d.info.memory);

    let mut succ = vec![Vec::new(); n];
    for e in edges {
        succ[e.from].push(e.to);
    }
    let scc = strongly_connected(&succ);
    let in_loop = |e: &Edge| scc[e.from] == scc[e.to];

    let mut indegree = vec![0usize; n];
    let mut active = vec![Vec::new(); n];
    for e in edges {
        if in_loop(e) && has_memory(e.to) && !e.order {
            report.feedback.extend(e.link);
        } else {
            active[e.from].push(e.to);
            indegree[e.to] += 1;
        }
    }

    // Kahn's algorithm. Among the ready blocks, hardware inputs go first and hardware
    // outputs last (the "I/O image": inputs are sampled at the start of a step, outputs
    // written at its end whenever dependencies allow); ties are broken by declaration order.
    let class = |i: usize| scan_class(defs[i]);
    let mut ready: BinaryHeap<Reverse<(u8, usize)>> = (0..n)
        .filter(|&i| indegree[i] == 0)
        .map(|i| Reverse((class(i), i)))
        .collect();
    while let Some(Reverse((_, i))) = ready.pop() {
        report.order.push(i);
        for &j in &active[i] {
            indegree[j] -= 1;
            if indegree[j] == 0 {
                ready.push(Reverse((class(j), j)));
            }
        }
    }

    if report.order.len() < n {
        // Report only the loops themselves; blocks downstream of a loop are stuck too,
        // but that is a consequence, not a separate problem.
        let mut stuck: Vec<usize> = (0..n)
            .filter(|&i| indegree[i] > 0 && succ[i].iter().any(|&j| scc[j] == scc[i]))
            .collect();
        stuck.sort_by_key(|&i| (scc[i], i));
        for group in stuck.chunk_by(|&a, &b| scc[a] == scc[b]) {
            let ids: Vec<&str> = group.iter().map(|&i| logic.blocks[i].id.as_str()).collect();
            let by_order = edges
                .iter()
                .any(|e| e.order && group.contains(&e.from) && group.contains(&e.to));
            let message = if by_order {
                format!(
                    "цикл порядка выполнения: {} — уберите одну из связей «выполнить после»",
                    ids.join(", ")
                )
            } else {
                format!(
                    "цикл без блока с памятью: {} — разорвите его триггером или таймером",
                    ids.join(", ")
                )
            };
            report.block_error(DiagKind::Loop, ids[0], message);
        }
    }
}

/// Scan class of a block: 0 hardware input, 1 ordinary, 2 hardware output. A block is an
/// input (output) when it has a `pin` parameter that only reads (only drives) the pin;
/// a block with both kinds of pins is ordinary.
fn scan_class(def: Option<&BlockDef>) -> u8 {
    let Some(def) = def else { return 1 };
    let (mut input, mut output) = (false, false);
    for p in def.params.iter().filter(|p| p.kind == ParamKind::Pin) {
        match p.mode {
            crate::PinMode::In | crate::PinMode::Adc => input = true,
            crate::PinMode::Out | crate::PinMode::Pwm | crate::PinMode::Dac => output = true,
            crate::PinMode::Io => {}
        }
    }
    match (input, output) {
        (true, false) => 0,
        (false, true) => 2,
        _ => 1,
    }
}

/// Tarjan's algorithm. Returns the component number of each node.
pub(super) fn strongly_connected(succ: &[Vec<usize>]) -> Vec<usize> {
    struct State<'a> {
        succ: &'a [Vec<usize>],
        index: Vec<Option<usize>>,
        low: Vec<usize>,
        on_stack: Vec<bool>,
        stack: Vec<usize>,
        comp: Vec<usize>,
        next_index: usize,
        next_comp: usize,
    }

    pub(super) fn visit(s: &mut State, v: usize) {
        s.index[v] = Some(s.next_index);
        s.low[v] = s.next_index;
        s.next_index += 1;
        s.stack.push(v);
        s.on_stack[v] = true;
        for k in 0..s.succ[v].len() {
            let w = s.succ[v][k];
            match s.index[w] {
                None => {
                    visit(s, w);
                    s.low[v] = s.low[v].min(s.low[w]);
                }
                Some(wi) if s.on_stack[w] => s.low[v] = s.low[v].min(wi),
                Some(_) => {}
            }
        }
        if Some(s.low[v]) == s.index[v] {
            while let Some(w) = s.stack.pop() {
                s.on_stack[w] = false;
                s.comp[w] = s.next_comp;
                if w == v {
                    break;
                }
            }
            s.next_comp += 1;
        }
    }

    let n = succ.len();
    let mut s = State {
        succ,
        index: vec![None; n],
        low: vec![0; n],
        on_stack: vec![false; n],
        stack: Vec::new(),
        comp: vec![0; n],
        next_index: 0,
        next_comp: 0,
    };
    for v in 0..n {
        if s.index[v].is_none() {
            visit(&mut s, v);
        }
    }
    s.comp
}

/// Blocks sharing a variable, tag, array or structure, at least one of them writing, with no
/// path of links (or «выполнить после») between them: only the order of lines decides.
pub(super) fn check_ambiguous_order(
    logic: &Logic,
    defs: &[Option<&BlockDef>],
    edges: &[Edge],
    report: &mut Report,
) {
    use crate::array_blocks::{array_name, ArrayOp, DEST_PARAM};
    use crate::struct_blocks::{struct_name, PACK};

    let n = logic.blocks.len();
    let mut succ = vec![Vec::new(); n];
    for e in edges {
        succ[e.from].push(e.to);
    }
    // An output block (no outputs of its own) drives its tag; any other one reads it.
    let drives = |i: usize| defs[i].is_some_and(|d| d.outputs.is_empty());
    let tag_participant = |i: usize| {
        let block = &logic.blocks[i];
        if crate::widget_blocks::is_web_sink(&block.kind) {
            defs[i].is_some_and(|def| logic.widget_input_driven(block, def))
        } else {
            true
        }
    };
    let mut uses: std::collections::BTreeMap<(&str, String), Vec<(usize, bool)>> =
        std::collections::BTreeMap::new();
    let mut add = |kind: &'static str, name: &str, i: usize, writes: bool| {
        uses.entry((kind, name.to_owned()))
            .or_default()
            .push((i, writes));
    };
    for (i, b) in logic.blocks.iter().enumerate() {
        if let Some(v) = b.var_name() {
            add("var", v, i, b.kind == crate::vars::VAR_SET);
        }
        if let Some(t) = &b.tag {
            if tag_participant(i) {
                add("tag", t, i, drives(i));
            }
            if let Some(owner) = logic.blocks.iter().position(|o| o.id == *t) {
                if tag_participant(owner) {
                    add("tag", t, owner, drives(owner));
                }
            }
        }
        if let Some(a) = array_name(b) {
            let op = ArrayOp::from_kind(&b.kind);
            let writes = matches!(
                op,
                Some(
                    ArrayOp::Set | ArrayOp::Fill | ArrayOp::Shift | ArrayOp::Ring | ArrayOp::Stack
                )
            );
            add("array", a, i, writes);
            if op == Some(ArrayOp::Copy) {
                if let Some(ParamValue::Text(dest)) = b.params.get(DEST_PARAM) {
                    add("array", dest, i, true);
                }
            }
        }
        if let Some(s) = struct_name(b) {
            add("struct", s, i, b.kind == PACK);
        }
    }
    let reaches = |from: usize, to: usize| {
        let mut seen = vec![false; n];
        let mut stack = vec![from];
        while let Some(k) = stack.pop() {
            if k == to {
                return true;
            }
            for &m in &succ[k] {
                if !std::mem::replace(&mut seen[m], true) {
                    stack.push(m);
                }
            }
        }
        false
    };
    let mut told = std::collections::BTreeSet::new();
    for group in uses.values() {
        for (x, &(i, wi)) in group.iter().enumerate() {
            for &(j, wj) in &group[x + 1..] {
                let pair = (i.min(j), i.max(j));
                if i == j || !(wi || wj) || told.contains(&pair) {
                    continue;
                }
                if reaches(i, j) || reaches(j, i) {
                    continue;
                }
                told.insert(pair);
                let (a, b) = (&logic.blocks[pair.0].id, &logic.blocks[pair.1].id);
                report.push(
                    DiagKind::OrderAmbiguous,
                    Severity::Warning,
                    Some(a),
                    None,
                    format!(
                        "порядок блоков «{a}» и «{b}» задан только порядком строк — свяжите их \
                         или добавьте «выполнить после»"
                    ),
                );
            }
        }
    }
}
