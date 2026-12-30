/* CrabLogic <-> CrabDashbord bridge:
 * Synchronizes CrabLogic's project schema (web_ui + web_* blocks in web.toml)
 * with window.CrabDash via POST /api/get_schema and POST /api/batch. */
(function () {
  'use strict';

  var CL = window.CL;
  var dash = window.CrabDash;
  if (!CL || !dash) return;
  CL.singleIdTag = true;

  var qp = new URLSearchParams(location.search);
  var isEmbed = qp.get('embed') === '1';
  var isView = qp.get('view') === '1';
  var showId = qp.get('show') || '';
  var frameDocument = isEmbed ? qp.get('frameDocument') : null;

  var COLS = 24;
  var ROWS = 30;
  var CELL = 24;

  var TYPE_TO_CL = {
    web_led: 'lamp',
    web_value: 'number',
    web_input: 'setpoint',
    web_chart: 'trend'
  };
  var CL_TO_TYPE = {
    lamp: 'web_led',
    number: 'web_value',
    setpoint: 'web_input',
    trend: 'web_chart'
  };
  var SUPPORTED_CL_TYPES = {
    lamp: true,
    button: true,
    number: true,
    setpoint: true,
    select: true,
    trend: true,
    switch: true,
    slider: true,
    gauge: true,
    tank: true,
    text: true,
    text_input: true,
    logger: true,
    label: true,
    clock: true,
    icon: true,
    shape: true,
    image: true,
    net: true
  };
  var WRITABLE_TYPES = {
    button: true,
    switch: true,
    slider: true,
    setpoint: true,
    select: true,
    text_input: true
  };
  var ICON_LIST = ['power', 'fan', 'valve', 'drop', 'heater', 'alert', 'temp', 'lock', 'temp', 'pump'];
  var ALIGN_LIST = ['left', 'center', 'right'];

  var snapshot = null; // { uiBlock: {id, params} | null, widgets: { [id]: { type, params } } }
  // The designer sends cloned panel snapshots. After an acknowledged rename,
  // the live edit model can still carry the original _crabId until reload.
  var renamedIds = Object.create(null);
  function currentSchemaId(id) {
    var seen = Object.create(null);
    while (id && renamedIds[id] && !seen[id]) { seen[id] = true; id = renamedIds[id]; }
    return id;
  }
  var syncing = null;
  var saveError = null, failedPanel = null;
  var dirty = false;
  var suppressed = false;
  var initialized = false;
  var readVersion = 0;
  var lastSchemaJson = '';
  var lastSavedDashboardJson = '';
  var firstLoad = true;
  var extraPageProps = {
    cardBg: '',
    theme: 'light',
    soundTag: '',
    notifyTag: '',
    rows: ROWS
  };

  function api(cmd, args) {
    return window.crabCall(cmd, args);   // WebSocket with an HTTP fallback (crab-ws.js)
  }

  function toCrabType(clType) {
    var t = CL.resolveType(clType);
    if (!SUPPORTED_CL_TYPES[t]) return null;
    return CL_TO_TYPE[t] || ('web_' + t);
  }

  function toClType(crabType) {
    return TYPE_TO_CL[crabType] || CL.resolveType(crabType);
  }

  function parsePages(raw) {
    if (typeof raw !== 'string' || !raw.trim()) return ['Главная'];
    var arr = raw.split(';').map(function (s) { return s.trim(); }).filter(Boolean);
    return arr.length ? arr : ['Главная'];
  }

  function mapShapeToCl(v) {
    var n = v | 0;
    if (n === 0 || n === 8) return 'line_h';
    if (n === 1 || n === 9) return 'line_v';
    if (n === 3) return 'circle';
    return 'rect';
  }

  function mapShapeToCrab(s, prevShape) {
    if (s === 'line_h') return (prevShape === 8) ? 8 : 0;
    if (s === 'line_v') return (prevShape === 9) ? 9 : 1;
    if (s === 'circle') return 3;
    if (s === 'rect') return (prevShape === 2 || prevShape === 4 || prevShape === 5 || prevShape === 6 || prevShape === 7 || prevShape === 10) ? prevShape : 2;
    return 2;
  }

  function mapIconToCl(v) {
    return ICON_LIST[v | 0] || 'pump';
  }

  function mapIconToCrab(s, prevIcon) {
    if (typeof prevIcon === 'number' && ICON_LIST[prevIcon] === s) return prevIcon;
    var idx = ICON_LIST.indexOf(s);
    return idx >= 0 ? idx : 0;
  }

  function mapAlignToCl(v) {
    return ALIGN_LIST[v | 0] || 'left';
  }

  function mapAlignToCrab(s) {
    var idx = ALIGN_LIST.indexOf(s);
    return idx >= 0 ? idx : 0;
  }

  function numOrNull(v) {
    return typeof v === 'number' && isFinite(v) ? v : null;
  }

  function extractWidgetProps(b, clType) {
    var props = CL.defaultProps(clType);
    if (clType === 'label') {
      if (typeof b.caption === 'string') props.text = b.caption;
    } else if (typeof b.caption === 'string') {
      props.label = b.caption;
    }
    if (clType === 'select' && typeof b.options === 'string') props.options = b.options;
    if (typeof b.unit === 'string' && 'units' in props) props.units = b.unit;
    if (numOrNull(b.decimals) !== null && 'decimals' in props) props.decimals = b.decimals | 0;
    if (numOrNull(b.min) !== null && 'min' in props) props.min = b.min;
    if (numOrNull(b.max) !== null && 'max' in props) props.max = b.max;
    if (numOrNull(b.step) !== null && 'step' in props) props.step = b.step;
    if (clType === 'select' || clType === 'trend') props.integer = b.integer === true;
    else if (typeof b.integer === 'boolean' && 'integer' in props) props.integer = b.integer;
    if (typeof b.secret === 'boolean' && 'secret' in props) props.secret = b.secret;
    if (typeof b.url === 'string' && 'url' in props) props.url = b.url;
    if (numOrNull(b.thickness) !== null && 'thickness' in props) props.thickness = b.thickness | 0;
    if (typeof b.fit === 'boolean' && 'fit' in props) props.fit = b.fit ? 'contain' : 'cover';
    if (numOrNull(b.align) !== null && 'align' in props) props.align = mapAlignToCl(b.align);
    if (typeof b.seconds === 'boolean' && 'showSeconds' in props) props.showSeconds = b.seconds;
    if (typeof b.date === 'boolean' && 'showDate' in props) props.showDate = b.date;
    if (numOrNull(b.max_lines) !== null && 'maxLines' in props) props.maxLines = b.max_lines | 0;
    if (typeof b.show_time === 'boolean' && 'showTime' in props) props.showTime = b.show_time;
    if (numOrNull(b.font_size) !== null && 'fontSize' in props) props.fontSize = b.font_size | 0;
    if (clType === 'shape' && numOrNull(b.shape) !== null) props.shape = mapShapeToCl(b.shape);
    if (clType === 'icon' && numOrNull(b.icon) !== null) props.icon = mapIconToCl(b.icon);
    return props;
  }

  function blockParamsSnapshot(b) {
    var out = {};
    Object.keys(b).forEach(function (k) {
      if (k !== 'id' && k !== 'type' && k !== 'tag') out[k] = b[k];
    });
    return out;
  }

  // The primary trend tag is the widget's real schema block. Further tags are
  // independent chart slots linked to the primary by series_owner / series_index.
  function seriesNumber(key) {
    if (key === 'value') return 1;
    var m = /^value([2-9]|[1-9][0-9]+)$/.exec(key);
    return m ? Number(m[1]) : 0;
  }
  function seriesKeys(w) {
    return Object.keys(w.bind || {}).filter(function (k) { return seriesNumber(k) && w.bind[k]; })
      .sort(function (a, b) { return seriesNumber(a) - seriesNumber(b); });
  }
  function chartTag(block, props) {
    var signal = Number(block.signal) || (block.integer === true ? 2 : 1);
    var tag = { name: block.id, _crabId: block.id, type: signal === 3 ? 'bool' : 'number', writable: false, outputOnly: false };
    if (tag.type === 'number') tag.cType = signal === 2 ? 'int' : 'float';
    if (props && numOrNull(props.min) !== null) tag.min = props.min;
    if (props && numOrNull(props.max) !== null) tag.max = props.max;
    return tag;
  }
  function chartSignal(tag, props) {
    if (tag && tag.type === 'bool') return 3;
    if (tag && tag.type === 'number') return tag.cType === 'int' ? 2 : 1;
    return props && props.integer === true ? 2 : 1;
  }

  function schemaToPanel(schema) {
    var blocks = (schema && schema.logic && Array.isArray(schema.logic.block)) ? schema.logic.block : [];
    var ui = null;
    var webBlocks = [];
    blocks.forEach(function (b) {
      if (!b || typeof b.type !== 'string') return;
      if (b.type === 'web_ui') ui = b;
      else if (b.type.indexOf('web_') === 0 && !b.tag) webBlocks.push(b);
    });

    var pages = ui ? parsePages(ui.pages) : ['Главная'];
    var tags = [];
    var widgets = [];
    var snapWidgets = Object.create(null);
    var seriesByOwner = Object.create(null);
    webBlocks.forEach(function (b) {
      if (b.type !== 'web_chart' || typeof b.series_owner !== 'string' || !b.series_owner) return;
      snapWidgets[b.id] = { type: b.type, params: blockParamsSnapshot(b) };
      (seriesByOwner[b.series_owner] || (seriesByOwner[b.series_owner] = [])).push(b);
    });

    webBlocks.forEach(function (b) {
      if (b.type === 'web_chart' && b.series_owner) return;
      var clType = toClType(b.type);
      var def = CL.widgets[clType];
      if (!def) return;

      var placed = (b.row | 0) >= 1;
      var x = Math.max(0, Math.min(COLS - 1, ((b.col | 0) || 1) - 1));
      var y = placed ? Math.max(0, (b.row | 0) - 1) : 0;
      var w = Math.max(1, Math.min(COLS, (b.w | 0) || def.size.w || 6));
      var h = Math.max(1, (b.h | 0) || def.size.h || 4);
      var page = Math.max(0, Math.min(pages.length - 1, ((b.page | 0) || 1) - 1));
      var layer = numOrNull(b.layer) !== null ? (b.layer | 0) : (def.defaultLayer | 0);
      var props = extractWidgetProps(b, clType);

      var bind = {};
      if (Array.isArray(def.tags) && def.tags.length > 0) {
        var tagType = 'number';
        if (clType === 'lamp' || clType === 'button' || clType === 'switch' || clType === 'icon') tagType = 'bool';
        else if (clType === 'text' || clType === 'text_input' || clType === 'logger') tagType = 'string';
        var tagObj = {
          name: b.id,
          type: tagType,
          writable: !!WRITABLE_TYPES[clType],
          outputOnly: WRITABLE_TYPES[clType] ? b.output_only === true : false
        };
        if (tagType === 'number') {
          if (clType === 'setpoint' || clType === 'select' || clType === 'trend') tagObj.cType = props.integer === true ? 'int' : 'float';
          if (numOrNull(props.min) !== null) tagObj.min = props.min;
          if (numOrNull(props.max) !== null) tagObj.max = props.max;
        }
        if (clType === 'trend') tagObj = chartTag(b, props);
        tags.push(tagObj);
        bind.value = b.id;
        if (clType === 'trend') {
          (seriesByOwner[b.id] || []).slice().sort(function (a, z) {
            return (a.series_index || 2) - (z.series_index || 2);
          }).forEach(function (child) {
            var n = Math.max(2, Number(child.series_index) || 2);
            while (bind['value' + n]) n++;
            bind['value' + n] = child.id;
            tags.push(chartTag(child, props));
          });
        }
      }

      widgets.push({
        id: b.id,
        _crabId: b.id,
        type: clType,
        page: page,
        card: 0,
        placed: placed,
        x: x,
        y: y,
        w: w,
        h: h,
        layer: layer,
        color: typeof b.color === 'string' ? b.color : '',
        back: typeof b.back === 'string' ? b.back : '',
        bind: bind,
        props: props
      });

      snapWidgets[b.id] = {
        type: b.type,
        params: blockParamsSnapshot(b)
      };
    });

    snapshot = {
      uiBlock: ui ? { id: ui.id, params: blockParamsSnapshot(ui) } : null,
      widgets: snapWidgets
    };

    return {
      version: CL.FORMAT_VERSION,
      enabled: ui ? ui.enabled !== false : true,
      title: (ui && typeof ui.title === 'string' && ui.title) ? ui.title : 'Панель управления',
      pages: pages,
      pageCards: pages.map(function () { return ['Карточка 1']; }),
      password: (ui && typeof ui.password === 'string') ? ui.password : '',
      system: ui ? ui.system !== false : true,
      bg: (ui && typeof ui.bg === 'string') ? ui.bg : '',
      cardBg: extraPageProps.cardBg,
      theme: extraPageProps.theme,
      soundTag: extraPageProps.soundTag,
      notifyTag: extraPageProps.notifyTag,
      tiles: ui ? ui.tiles === true : false,
      grid: { cols: COLS, rows: extraPageProps.rows || ROWS, cell: CELL },
      tags: tags,
      widgets: widgets
    };
  }

  function sanitizeId(raw, used) {
    var base = String(raw || 'w').replace(/[^\p{L}\p{N}_-]/gu, '_');
    if (!base) base = 'w';
    var id = base;
    var n = 1;
    while (used[id]) {
      id = base + '_' + n;
      n++;
    }
    used[id] = true;
    return id;
  }

  function widgetTagObj(w, tagsByName) {
    if (!tagsByName || !w.bind) return null;
    var keys = Object.keys(w.bind);
    for (var i = 0; i < keys.length; i++) {
      var t = tagsByName[w.bind[keys[i]]];
      if (t) return t;
    }
    return null;
  }

  function widgetToCrabParams(w, prevParams, tagsByName) {
    var clType = CL.resolveType(w.type);
    var p = w.props || {};
    var prev = prevParams || {};
    var out = {
      col: Math.max(1, Math.min(COLS, Math.round(w.x || 0) + 1)),
      row: w.placed === false ? 0 : Math.max(1, Math.round(w.y || 0) + 1),
      w: Math.max(1, Math.min(COLS, Math.round(w.w || 1))),
      h: Math.max(1, Math.round(w.h || 1)),
      page: Math.max(1, (w.page | 0) + 1),
      layer: w.layer | 0,
      color: typeof w.color === 'string' ? w.color : '',
      back: typeof w.back === 'string' ? w.back : ''
    };
    if (WRITABLE_TYPES[clType]) {
      var tagObj = widgetTagObj(w, tagsByName);
      if (tagObj) out.output_only = !!tagObj.outputOnly;
    }

    if (clType === 'label') {
      out.caption = typeof p.text === 'string' ? p.text : '';
    } else if (typeof p.label === 'string') {
      out.caption = p.label;
    }
    if (clType === 'select' && typeof p.options === 'string') out.options = p.options;
    if ('units' in p && typeof p.units === 'string') out.unit = p.units;
    if ('decimals' in p && numOrNull(p.decimals) !== null) out.decimals = p.decimals | 0;
    if ('min' in p && numOrNull(p.min) !== null) out.min = p.min;
    if ('max' in p && numOrNull(p.max) !== null) out.max = p.max;
    if ('step' in p && numOrNull(p.step) !== null) out.step = p.step;
    if (clType === 'trend') {
      out.signal = chartSignal(tagsByName && w.bind && tagsByName[w.bind.value], p);
      out.series_owner = '';
      out.series_index = 0;
    } else if ('integer' in p && typeof p.integer === 'boolean') out.integer = p.integer;
    if ('secret' in p && typeof p.secret === 'boolean') out.secret = p.secret;
    if ('url' in p && typeof p.url === 'string') out.url = p.url;
    if ('thickness' in p && numOrNull(p.thickness) !== null) out.thickness = p.thickness | 0;
    if ('fit' in p && typeof p.fit === 'string') out.fit = p.fit !== 'cover';
    if ('align' in p && typeof p.align === 'string') out.align = mapAlignToCrab(p.align);
    if ('showSeconds' in p && typeof p.showSeconds === 'boolean') out.seconds = p.showSeconds;
    if ('showDate' in p && typeof p.showDate === 'boolean') out.date = p.showDate;
    if ('maxLines' in p && numOrNull(p.maxLines) !== null) out.max_lines = p.maxLines | 0;
    if ('showTime' in p && typeof p.showTime === 'boolean') out.show_time = p.showTime;
    if ('fontSize' in p && numOrNull(p.fontSize) !== null) out.font_size = p.fontSize | 0;
    if (clType === 'shape' && typeof p.shape === 'string') out.shape = mapShapeToCrab(p.shape, prev.shape);
    if (clType === 'icon' && typeof p.icon === 'string') out.icon = mapIconToCrab(p.icon, prev.icon);
    return out;
  }

  function diffParams(nextParams, prevParams) {
    var diff = {};
    var hasDiff = false;
    Object.keys(nextParams).forEach(function (k) {
      if (!prevParams || nextParams[k] !== prevParams[k]) {
        diff[k] = nextParams[k];
        hasDiff = true;
      }
    });
    return hasDiff ? diff : null;
  }

  function buildBatchCommands(panel) {
    var cmds = [];
    var prevSnap = snapshot || { uiBlock: null, widgets: {} };
    var nextUiParams = {
      enabled: panel.enabled !== false,
      title: typeof panel.title === 'string' && panel.title ? panel.title : 'Панель управления',
      pages: Array.isArray(panel.pages) && panel.pages.length ? panel.pages.join(';') : 'Главная',
      password: typeof panel.password === 'string' ? panel.password : '',
      system: panel.system !== false,
      bg: typeof panel.bg === 'string' ? panel.bg : '',
      tiles: panel.tiles === true
    };

    var uiId = prevSnap.uiBlock ? prevSnap.uiBlock.id : 'ui';
    if (!prevSnap.uiBlock) {
      if (panel.widgets && panel.widgets.length > 0) {
        cmds.push({ name: 'add_block', args: { type: 'web_ui', id: uiId, params: nextUiParams } });
      }
    } else {
      var uiDiff = diffParams(nextUiParams, prevSnap.uiBlock.params);
      if (uiDiff) cmds.push({ name: 'set_params', args: { id: uiId, params: uiDiff } });
    }

    var usedIds = Object.create(null);
    usedIds[uiId] = true;
    var exactMatch = Object.create(null);
    (panel.widgets || []).forEach(function (w) {
      if (prevSnap.widgets[w.id]) exactMatch[w.id] = true;
      if (CL.resolveType(w.type) === 'trend') seriesKeys(w).forEach(function (key) {
        if (prevSnap.widgets[w.bind[key]]) exactMatch[w.bind[key]] = true;
      });
    });
    Object.keys(prevSnap.widgets).forEach(function (id) {
      if (exactMatch[id]) usedIds[id] = true;
    });

    var tagsByName = Object.create(null);
    (panel.tags || []).forEach(function (t) {
      if (t && t.name) tagsByName[t.name] = t;
    });

    var seriesNames = Object.create(null);
    (panel.widgets || []).forEach(function (w) {
      if (CL.resolveType(w.type) !== 'trend') return;
      if (!/^[\p{L}\p{N}_-]+$/u.test(w.id)) throw new Error('Недопустимое имя тега графика: ' + w.id);
      seriesKeys(w).forEach(function (key) {
        if (key === 'value') return;
        var name = w.bind[key];
        if (!/^[\p{L}\p{N}_-]+$/u.test(name)) throw new Error('Недопустимое имя тега графика: ' + name);
        if (seriesNames[name] || (panel.widgets || []).some(function (other) { return other.id === name; })) {
          throw new Error('Повторный тег графика: ' + name);
        }
        seriesNames[name] = true;
      });
    });
    var renamedFrom = Object.create(null);
    var nextWidgets = Object.create(null);
    (panel.widgets || []).forEach(function (w) {
      var crabType = toCrabType(w.type);
      if (!crabType) return;
      var prev = prevSnap.widgets[w.id];
      var id = w.id;
      function normalizePrimary() {
        if (crabType !== 'web_chart' || !w.bind) return;
        var name = w.bind.value;
        if (name && name !== id && tagsByName[name]) {
          var tag = tagsByName[name];
          tag.name = id;
          tagsByName[id] = tag;
          delete tagsByName[name];
        }
        w.bind.value = id;
        w.id = id;
      }
      var primaryIdentity = crabType === 'web_chart' && w.bind && tagsByName[w.bind.value];
      var priorWidget = currentSchemaId(w._crabId || (primaryIdentity && primaryIdentity._crabId));
      // Promotion keeps the surviving schema owner (and its wires), rather
      // than renaming the deleted primary over the surviving tag. Other
      // children are reparented below before the old primary is removed.
      if (prev && prev.params.series_owner &&
          (crabType !== 'web_chart' || priorWidget !== w.id || prev.type !== 'web_chart')) {
        throw new Error('Тег уже принадлежит ряду другого графика: ' + w.id);
      }
      if (prev && crabType === 'web_chart' && priorWidget && priorWidget !== w.id && prevSnap.widgets[priorWidget]) {
        throw new Error('Конфликт имён тегов графика: ' + w.id);
      }
      if (!prev && priorWidget && prevSnap.widgets[priorWidget] && !exactMatch[priorWidget] && !renamedFrom[priorWidget] && prevSnap.widgets[priorWidget].type === crabType) {
        var oldId = priorWidget;
        if (!/^[\p{L}\p{N}_-]+$/u.test(id) || usedIds[id]) {
          id = sanitizeId(id, usedIds);
        } else {
          usedIds[id] = true;
        }
        cmds.push({ name: 'rename_block', args: { id: oldId, new_id: id } });
        renamedFrom[oldId] = id;
        w._crabId = id;
        w.id = id;
        normalizePrimary();
        prev = prevSnap.widgets[oldId];
      }
      if (!prev) {
        if (!/^[\p{L}\p{N}_-]+$/u.test(id) || usedIds[id]) {
          id = sanitizeId(id, usedIds);
        } else {
          usedIds[id] = true;
        }
        normalizePrimary();
        var params = widgetToCrabParams(w, null, tagsByName);
        cmds.push({ name: 'add_block', args: { type: crabType, id: id, params: params } });
        w._crabId = id;
        nextWidgets[id] = { type: crabType, params: params };
      } else {
        var nextParams = widgetToCrabParams(w, prev.params, tagsByName);
        var changed = diffParams(nextParams, prev.params);
        if (changed) {
          cmds.push({ name: 'set_params', args: { id: id, params: changed } });
        }
        var merged = Object.assign({}, prev.params, nextParams);
        w._crabId = id;
        nextWidgets[id] = { type: prev.type, params: merged };
      }
    });

    // Second and subsequent chart series have their own schema owners, not
    // additional placed widgets. Their raw names are real tag/block IDs.
    (panel.widgets || []).forEach(function (w) {
      if (CL.resolveType(w.type) !== 'trend' || !nextWidgets[w.id]) return;
      var owner = w.id;
      var parent = nextWidgets[owner].params;
      var primary = w.bind && tagsByName[w.bind.value];
      if (primary) primary._crabId = owner;
      seriesKeys(w).forEach(function (key) {
        if (key === 'value') return;
        var name = w.bind[key];
        var tag = tagsByName[name];
        if (!tag) return;
        var prev = prevSnap.widgets[name];
        // Never commandeer another widget's schema block as a chart series.
        if (prev && (prev.type !== 'web_chart' || !prev.params.series_owner)) {
          throw new Error('Имя тега графика уже занято виджетом: ' + name);
        }
        if (nextWidgets[name]) throw new Error('Повторный тег графика: ' + name);
        var id = name;
        var priorId = currentSchemaId(tag._crabId);
        var original = priorId && prevSnap.widgets[priorId];
        if (!original && priorId && priorId !== name) {
          // After a successful previous rename the live panel may still have
          // the original id. Recover by the stable graph binding index.
          priorId = Object.keys(prevSnap.widgets).find(function (candidate) {
            var p = prevSnap.widgets[candidate];
            return p.type === 'web_chart' && p.params.series_index === seriesNumber(key) &&
              (p.params.series_owner === owner || p.params.series_owner === w._crabId) && !exactMatch[candidate];
          });
          original = priorId && prevSnap.widgets[priorId];
        }
        if (!prev && original && original.type === 'web_chart' && original.params.series_owner &&
            !exactMatch[priorId] && !renamedFrom[priorId]) {
          if (!/^[\p{L}\p{N}_-]+$/u.test(id) || usedIds[id]) id = sanitizeId(id, usedIds);
          else usedIds[id] = true;
          renamedFrom[priorId] = id;
          cmds.push({ name: 'rename_block', args: { id: priorId, new_id: id } });
          prev = original;
        } else if (!prev) {
          if (!/^[\p{L}\p{N}_-]+$/u.test(id) || usedIds[id]) id = sanitizeId(id, usedIds);
          else usedIds[id] = true;
        }
        if (id !== name) {
          w.bind[key] = id;
          tag.name = id;
          tagsByName[id] = tag;
          delete tagsByName[name];
        }
        tag._crabId = id;
        var params = Object.assign({}, widgetToCrabParams(w, prev ? prev.params : null, tagsByName), {
          row: 0, series_owner: owner, series_index: seriesNumber(key), signal: chartSignal(tag),
          // All lines of one graph have the same sampling cadence and retention.
          period: parent.period == null ? 5 : parent.period,
          points: parent.points == null ? 60 : parent.points
        });
        if (!prev) cmds.push({ name: 'add_block', args: { type: 'web_chart', id: id, params: params } });
        else {
          var changed = diffParams(params, prev.params);
          if (changed) cmds.push({ name: 'set_params', args: { id: id, params: changed } });
        }
        nextWidgets[id] = { type: 'web_chart', params: Object.assign({}, prev && prev.params, params) };
      });
    });
    // Children first, because deleting a primary also removes its owned series.
    Object.keys(prevSnap.widgets).sort(function (a, b) {
      return Number(!!prevSnap.widgets[b].params.series_owner) - Number(!!prevSnap.widgets[a].params.series_owner);
    }).forEach(function (id) {
      if (!nextWidgets[id] && !renamedFrom[id]) {
        cmds.push({ name: prevSnap.widgets[id].type === 'web_chart' ? 'remove_tag' : 'remove_block', args: { id: id } });
      }
    });

    var dashJson = JSON.stringify(panel);
    if (dashJson !== lastSavedDashboardJson) {
      cmds.push({ name: 'set_dashboard', args: { dashboard: panel } });
    }

    return {
      cmds: cmds,
      renames: renamedFrom,
      dashJson: dashJson,
      nextSnap: {
        uiBlock: (prevSnap.uiBlock || (panel.widgets && panel.widgets.length > 0)) ? { id: uiId, params: nextUiParams } : null,
        widgets: nextWidgets
      }
    };
  }

  function syncPanelToBackend(panel) {
    if (isView || suppressed || !initialized) return;
    if (syncing) {
      dirty = panel;
      return;
    }
    var plan;
    try { plan = buildBatchCommands(panel); }
    catch (err) { saveError = err; failedPanel = panel; console.error('crab-bridge batch plan:', err); return; }
    if (!plan.cmds.length) return;
    syncing = api('batch', { commands: plan.cmds })
      .then(function () {
        snapshot = plan.nextSnap;
        // Publish aliases only after the backend has committed the batch.
        Object.keys(plan.renames).forEach(function (old) { renamedIds[old] = plan.renames[old]; });
        lastSavedDashboardJson = plan.dashJson;
        saveError = failedPanel = null;
      })
      .catch(function (err) {
        saveError = err;
        failedPanel = panel;
        console.error('crab-bridge batch error:', err);
      })
      .finally(function () {
        syncing = null;
        if (dirty) {
          var next = dirty;
          dirty = null;
          syncPanelToBackend(next);
        }
      });
  }

  // The host must be able to leave the tab without cancelling a deferred edit or its request.
  function flushBackendSave() {
    dash.flushSave();
    if (!syncing && failedPanel) syncPanelToBackend(failedPanel);
    function wait() {
      if (syncing) return syncing.then(wait);
      if (saveError) return Promise.reject(saveError);
      return Promise.resolve();
    }
    return wait();
  }

  function reconcileDashboard(dashObj, fallbackPanel) {
    var m = CL.migrate(dashObj);
    var byId = Object.create(null);
    (fallbackPanel.widgets || []).forEach(function (w) { byId[w.id] = w; });
    var keptIds = Object.create(null);
    m.widgets = (m.widgets || []).filter(function (w) {
      var schemaWidget = byId[w.id];
      if (!schemaWidget) return false;
      // The integer flag selects a real schema port, not just a dashboard style.
      // Keep local layout and presentation, but never restore a stale port type.
      if ((w.type === 'setpoint' || w.type === 'select' || w.type === 'trend') && w.type === schemaWidget.type &&
          typeof schemaWidget.props.integer === 'boolean') {
        w.props.integer = schemaWidget.props.integer;
      }
      if (w.type === 'trend' && schemaWidget.type === 'trend') {
        var oldBind = w.bind || {};
        w.bind = Object.assign({}, schemaWidget.bind);
        // Older saved panels may contain a second series that never had a
        // corresponding block. Retain such an unmaterialized tag for migration
        // on the next save, but discard old schema-backed bindings after deletion.
        var savedTags = Object.create(null);
        (m.tags || []).forEach(function (t) { savedTags[t.name] = t; });
        Object.keys(oldBind).forEach(function (key) {
          if (key !== 'value' && seriesNumber(key) && oldBind[key] && !w.bind[key] &&
              savedTags[oldBind[key]] && !savedTags[oldBind[key]]._crabId) w.bind[key] = oldBind[key];
        });
      }
      keptIds[w.id] = true;
      return true;
    });
    (fallbackPanel.widgets || []).forEach(function (w) {
      if (!keptIds[w.id]) m.widgets.push(w);
    });
    m.enabled = fallbackPanel.enabled;
    if (Array.isArray(fallbackPanel.pages) && fallbackPanel.pages.length) {
      m.pages = fallbackPanel.pages.slice();
      m.pageCards = m.pages.map(function (_, pi) {
        return Array.isArray(m.pageCards && m.pageCards[pi]) && m.pageCards[pi].length
          ? m.pageCards[pi]
          : ['Карточка 1'];
      });
    }
    if (Array.isArray(fallbackPanel.tags) && fallbackPanel.tags.length) {
      var existing = Object.create(null);
      (m.tags || []).forEach(function (t) { existing[t.name] = t; });
      fallbackPanel.tags.forEach(function (t) {
        if (t._crabId && existing[t.name]) {
          // Trend ports are schema-owned; stale presentation must not change actual type.
          existing[t.name].type = t.type;
          existing[t.name]._crabId = t._crabId;
          if (t.cType) existing[t.name].cType = t.cType;
          else delete existing[t.name].cType;
        }
        if (!existing[t.name]) {
          m.tags.push(t);
        } else {
          if (t.writable) existing[t.name].outputOnly = !!t.outputOnly;
          var owner = byId[t.name];
          if (owner && (owner.type === 'setpoint' || owner.type === 'select' || owner.type === 'trend') && existing[t.name].type === 'number' &&
              !m.widgets.some(function (other) {
                return other.id !== owner.id && Object.values(other.bind || {}).indexOf(t.name) !== -1;
              })) {
            existing[t.name].cType = t.cType;
          }
        }
      });
    }
    var usedChartTags = Object.create(null);
    (m.widgets || []).forEach(function (w) {
      if (w.type === 'trend') seriesKeys(w).forEach(function (key) { usedChartTags[w.bind[key]] = true; });
    });
    m.tags = (m.tags || []).filter(function (t) { return !t._crabId || usedChartTags[t.name]; });
    return CL.migrate(m);
  }

  function hasUnsavedEdit() {
    return initialized && (syncing || dirty || failedPanel ||
      (typeof dash.hasPendingSave === 'function' && dash.hasPendingSave()));
  }

  function loadFromBackend() {
    if (hasUnsavedEdit()) return Promise.resolve();
    var version = ++readVersion;
    return api('get_schema', {})
      .then(function (schema) {
        if (version !== readVersion || hasUnsavedEdit()) return;
        var json = JSON.stringify(schema);
        if (json === lastSchemaJson) return;
        var fallbackPanel = schemaToPanel(schema);
        var panel = (schema.dashboard && typeof schema.dashboard === 'object' && Array.isArray(schema.dashboard.widgets))
          ? reconcileDashboard(schema.dashboard, fallbackPanel)
          : fallbackPanel;
        lastSavedDashboardJson = schema.dashboard ? JSON.stringify(panel) : '';
        var needsSeriesMigration = (panel.widgets || []).some(function (w) {
          return w.type === 'trend' && seriesKeys(w).some(function (key) {
            return key !== 'value' && !snapshot.widgets[w.bind[key]];
          });
        });
        suppressed = true;
        try {
          if (dash.loadPanel(panel, { resetHistory: true, silent: true, preserveUi: initialized }) === false) {
            throw new Error('Не удалось загрузить схему веб-панели.');
          }
          lastSchemaJson = json;
          renamedIds = Object.create(null);
          if (!initialized && frameDocument) {
            window.parent.postMessage({
              type: 'crab-view-ready', frameDocument: frameDocument,
              schema: dash.getSchema(), panel: dash.getPanel()
            }, '*');
          }
          initialized = true;
          if (firstLoad && showId) {
            firstLoad = false;
            var found = (panel.widgets || []).some(function (w) { return w.id === showId; });
            if (found && !isView) dash.openProps(showId);
          }
          firstLoad = false;
        } finally {
          suppressed = false;
        }
        if (needsSeriesMigration && !isView) syncPanelToBackend(panel);
      })
      .catch(function (err) {
        if (version !== readVersion) return;
        if (!initialized && frameDocument) {
          window.parent.postMessage({ type: 'crab-view-error', frameDocument: frameDocument, error: String(err) }, '*');
        }
        console.error('crab-bridge load error:', err);
      });
  }

  dash.onChange(function (panel) {
    if (panel && typeof panel === 'object') {
      extraPageProps.cardBg = typeof panel.cardBg === 'string' ? panel.cardBg : '';
      extraPageProps.theme = panel.theme === 'dark' ? 'dark' : 'light';
      extraPageProps.soundTag = typeof panel.soundTag === 'string' ? panel.soundTag : '';
      extraPageProps.notifyTag = typeof panel.notifyTag === 'string' ? panel.notifyTag : '';
      extraPageProps.rows = (panel.grid && typeof panel.grid.rows === 'number') ? (panel.grid.rows | 0) : ROWS;
    }
    if (!suppressed) syncPanelToBackend(panel);
  });

  window.addEventListener('message', function (ev) {
    if (ev.source !== window.parent || !ev.data) return;
    if (ev.data.type !== 'crab-designer') return;
    if (ev.data.reload) loadFromBackend();
    if (typeof ev.data.flushSave === 'number') {
      var id = ev.data.flushSave;
      flushBackendSave().then(function () {
        window.parent.postMessage({ type: 'crab-web-saved', id: id, ok: true }, '*');
      }, function (err) {
        window.parent.postMessage({ type: 'crab-web-saved', id: id, ok: false, error: String(err) }, '*');
      });
    }
  });

  if (!isEmbed && !isView) {
    setInterval(function () {
      if (!syncing && !dirty) loadFromBackend();
    }, 5000);
  }

  loadFromBackend();
})();
