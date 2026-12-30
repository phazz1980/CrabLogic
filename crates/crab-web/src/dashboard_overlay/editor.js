/* CrabLogic Widgets - Material-style panel editor with modal properties, pages,
 * ?embed=1 mode, cl v1 + crab-* postMessage protocols and window.CrabDash API. */
(function () {
  'use strict';
  var CL = window.CL, el = CL.util.el, isNum = CL.util.isNum;
  var $ = function (id) { return document.getElementById(id); };
  var LS_PANEL = 'cl.editor.panel', LS_CONN = 'cl.editor.conn';
  var LS_HIDE_LEFT = 'cl.editor.hideLeft', LS_HIDE_RIGHT = 'cl.editor.hideRight';
  var WIDTHS = { desktop: 1370, tablet: 720, 'tablet-land': 1048, phone: 360, 'phone-land': 740 };
  var WIDTH_MAP = {
    '': 'desktop', '768': 'tablet', '1024': 'tablet-land', '390': 'phone', '360': 'phone',
    desktop: 'desktop', tablet: 'tablet', 'tablet-land': 'tablet-land',
    phone: 'phone', 'phone-land': 'phone-land', landscape: 'phone-land'
  };

  var qp = new URLSearchParams(location.search);
  var isEmbed = qp.get('embed') === '1';
  var isView = qp.get('view') === '1';
  var noStorage = isView || qp.get('nostorage') === '1';
  if (isEmbed) document.body.classList.add('embed');
  if (isView) document.body.classList.add('view');

  // ---------- state ----------
  var model = isView || (isEmbed && noStorage)
    ? CL.migrate({ title: 'Ожидание подключения…', pages: ['Главная'], tags: [], widgets: [] })
    : (noStorage ? null : loadSaved()) || CL.migrate(CL.DEMO_PANEL);
  var sel = null, edit = !isView, widthMode = 'desktop', curPage = 0, propsId = null;
  var undoStack = [], redoStack = [], lastKey = '', lastT = 0;
  var changeListeners = [], simPorts = null;
  var hostCfg = { allowedWidgets: null, hiddenPageProps: null, customPageProps: null };
  var panel = new CL.Panel($('stage'), model, { edit: edit, showHeader: true, page: 0 });

  function currentSchema() {
    return CL.getSchema(Object.assign({}, hostCfg, { grid: model.grid }));
  }
  function postSchema() {
    var s = currentSchema();
    postToParent({
      cl: 'schema',
      apiVersion: CL.API_VERSION,
      formatVersion: CL.FORMAT_VERSION,
      schema: s,
      manifests: s.widgets,
      pageProps: s.pageProps,
      viewModes: s.viewModes
    });
    postToParent({
      type: 'crab-palette', title: 'Виджеты',
      items: sortedManifests().map(function (m) {
        return { key: m.type, name: m.title, icon: m.icon, description: m.description };
      })
    });
  }
  function postViewState() {
    postToParent({ cl: 'view', view: { edit: edit, width: widthMode, page: curPage, theme: model.theme } });
  }
  function configureHost(cfg) {
    if (!cfg || typeof cfg !== 'object') return;
    if ('allowedWidgets' in cfg) hostCfg.allowedWidgets = Array.isArray(cfg.allowedWidgets) ? cfg.allowedWidgets.slice() : null;
    if ('hiddenPageProps' in cfg) hostCfg.hiddenPageProps = Array.isArray(cfg.hiddenPageProps) ? cfg.hiddenPageProps.slice() : null;
    if ('customPageProps' in cfg) hostCfg.customPageProps = Array.isArray(cfg.customPageProps) ? cfg.customPageProps.slice() : null;
    renderPalette();
    postSchema();
  }

  function loadSaved() {
    try { var s = localStorage.getItem(LS_PANEL); return s ? CL.migrate(JSON.parse(s)) : null; } catch (e) { return null; }
  }
  function exportModel() {
    var m = CL.util.clone(model);
    delete m.__newer;
    return m;
  }
  function postToParent(msg) {
    if (window.parent !== window) { try { window.parent.postMessage(msg, '*'); } catch (e) { /* ignore */ } }
  }
  var saveTimer = 0;
  function save() {
    if (isView) return;
    $('saveState').textContent = 'Изменено…';
    clearTimeout(saveTimer);
    saveTimer = setTimeout(flushSave, 220);
  }

  function flushSave() {
    if (!saveTimer) return;
    clearTimeout(saveTimer);
    saveTimer = 0;
    var m = exportModel();
    if (!noStorage) {
      try { localStorage.setItem(LS_PANEL, JSON.stringify(m)); } catch (e) { /* quota */ }
    }
    $('saveState').textContent = noStorage ? 'В проекте' : 'Сохранено';
    changeListeners.forEach(function (f) { try { f(m); } catch (e) { /* host error */ } });
    postToParent({ cl: 'panel', panel: m });
  }

  function find(id) { for (var i = 0; i < model.widgets.length; i++) if (model.widgets[i].id === id) return model.widgets[i]; return null; }
  function toast(msg) {
    var t = $('toast');
    t.textContent = msg; t.classList.add('show');
    $('hintTxt').textContent = msg;
    clearTimeout(toast.t); toast.t = setTimeout(function () { t.classList.remove('show'); }, 3200);
  }

  // ---------- undo + change ----------
  function pushUndo(key) {
    var now = Date.now();
    if (key && key === lastKey && now - lastT < 1500) { lastT = now; return; }
    undoStack.push(JSON.stringify(model));
    if (undoStack.length > 100) undoStack.shift();
    redoStack = []; lastKey = key || ''; lastT = now;
  }
  function change(fn, key, flags) {
    pushUndo(key);
    fn();
    refresh(flags || { tags: true, pageFields: true, tabs: true, unplaced: true, check: true });
  }
  function restore(json) {
    model = CL.migrate(JSON.parse(json));
    if (curPage >= model.pages.length) curPage = Math.max(0, model.pages.length - 1);
    if (sel && !find(sel)) sel = null;
    lastKey = '';
    refresh({ tags: true, pageFields: true, tabs: true, unplaced: true, check: true });
    if ($('tagDlg').open) $('tagDlg').close();
    if ($('propsDlg').open && propsId) { if (find(propsId)) renderPropsDialog(); else $('propsDlg').close(); }
  }
  function undo() { if (!undoStack.length) return; redoStack.push(JSON.stringify(model)); restore(undoStack.pop()); }
  function redo() { if (!redoStack.length) return; undoStack.push(JSON.stringify(model)); restore(redoStack.pop()); }

  function refresh(f) {
    f = f || {};
    if (curPage >= model.pages.length) curPage = model.pages.length - 1;
    panel.page = curPage;
    panel.setModel(model);
    decorate();
    if (f.tags) renderTags();
    if (f.pageFields) syncPageFields();
    if (f.tabs) renderTabs();
    if (f.unplaced) renderUnplaced();
    renderCheck();
    syncFooter();
    $('bUndo').disabled = !undoStack.length;
    $('bRedo').disabled = !redoStack.length;
    if (simPorts) pushSim();
    if (f.silent) clearTimeout(saveTimer);
    else save();
  }

  // ---------- left panel: page settings + tags ----------
  function fillSystemTagSelect(sel, type, current) {
    if (!sel) return;
    sel.textContent = '';
    var none = el('option', '', '— не выбран —');
    none.value = '';
    sel.appendChild(none);
    var found = !current;
    model.tags.forEach(function (t) {
      if (t.type !== type && t.name !== current) return;
      var ok = t.type === type;
      var o = el('option', '', t.name + (ok ? '' : ' (не подходит)'));
      o.value = t.name;
      sel.appendChild(o);
      if (t.name === current) found = true;
    });
    if (current && !found) {
      var miss = el('option', '', current + ' (удалён)');
      miss.value = current;
      sel.appendChild(miss);
    }
    sel.value = current || '';
  }
  function syncSystemTagSelects() {
    if ($('pSoundTag') && document.activeElement !== $('pSoundTag')) $('pSoundTag').value = model.soundTag || '';
    if ($('pNotifyTag') && document.activeElement !== $('pNotifyTag')) $('pNotifyTag').value = model.notifyTag || '';
  }
  function syncPageFields() {
    if ($('pEnabled')) $('pEnabled').checked = model.enabled !== false;
    if (document.activeElement !== $('pTitle')) $('pTitle').value = model.title;
    if ($('pPages') && document.activeElement !== $('pPages')) $('pPages').value = model.pages.join('; ');
    if (document.activeElement !== $('pPass')) $('pPass').value = model.password || '';
    $('pSystem').checked = model.system !== false;
    var bgVal = model.bg || '';
    if (document.activeElement !== $('pBg')) $('pBg').value = bgVal;
    $('pBgPick').value = toHex6(bgVal, '#f3f4f5');
    $('pBgPick').classList.toggle('is-empty', !bgVal);
    $('pBgClear').hidden = !bgVal;
    $('pTiles').checked = model.tiles !== false;
    var cVal = model.cardBg || '';
    var cCol = cVal === 'inherit' ? '' : cVal;
    if (document.activeElement !== $('pCardBg')) $('pCardBg').value = cCol;
    $('pCardPick').value = toHex6(cCol, '#ffffff');
    $('pCardPick').classList.toggle('is-empty', !cCol);
    $('pCardClear').hidden = !cVal;
    $('pCardInherit').checked = cVal === 'inherit';
    if (document.activeElement !== $('pRows')) $('pRows').value = String(gridRows());
    syncSystemTagSelects();
  }
  if ($('pEnabled')) $('pEnabled').addEventListener('change', function () { change(function () { model.enabled = $('pEnabled').checked; }, null, {}); });
  $('pTitle').addEventListener('input', function () { change(function () { model.title = $('pTitle').value || 'Панель управления'; }, 'title', {}); });
  $('pPass').addEventListener('input', function () { change(function () { model.password = $('pPass').value; }, 'pass', {}); });
  $('pSystem').addEventListener('change', function () { change(function () { model.system = $('pSystem').checked; }, null, {}); });
  $('pBg').addEventListener('input', function () {
    var v = $('pBg').value.trim();
    $('pBgPick').value = toHex6(v, '#f3f4f5');
    $('pBgPick').classList.toggle('is-empty', !v);
    $('pBgClear').hidden = !v;
    change(function () { model.bg = v; }, 'bg', {});
  });
  $('pBgPick').addEventListener('input', function () {
    var v = $('pBgPick').value;
    $('pBg').value = v;
    $('pBgPick').classList.remove('is-empty');
    $('pBgClear').hidden = false;
    change(function () { model.bg = v; }, 'bg', {});
  });
  $('pBgClear').addEventListener('click', function () {
    $('pBg').value = '';
    $('pBgPick').value = '#f3f4f5';
    $('pBgPick').classList.add('is-empty');
    $('pBgClear').hidden = true;
    change(function () { model.bg = ''; }, 'bg', {});
  });
  $('pCardBg').addEventListener('input', function () {
    var v = $('pCardBg').value.trim();
    $('pCardPick').value = toHex6(v, '#ffffff');
    $('pCardPick').classList.toggle('is-empty', !v);
    $('pCardClear').hidden = !v;
    $('pCardInherit').checked = false;
    change(function () { model.cardBg = v; }, 'cardBg', {});
  });
  $('pCardPick').addEventListener('input', function () {
    var v = $('pCardPick').value;
    $('pCardBg').value = v;
    $('pCardPick').classList.remove('is-empty');
    $('pCardClear').hidden = false;
    $('pCardInherit').checked = false;
    change(function () { model.cardBg = v; }, 'cardBg', {});
  });
  $('pCardClear').addEventListener('click', function () {
    $('pCardBg').value = '';
    $('pCardPick').value = '#ffffff';
    $('pCardPick').classList.add('is-empty');
    $('pCardClear').hidden = true;
    $('pCardInherit').checked = false;
    change(function () { model.cardBg = ''; }, 'cardBg', {});
  });
  $('pCardInherit').addEventListener('change', function () {
    change(function () { model.cardBg = $('pCardInherit').checked ? 'inherit' : ''; }, 'cardBg', { pageFields: true });
  });
  $('pTiles').addEventListener('change', function () { change(function () { model.tiles = $('pTiles').checked; }, null, {}); });
  function setSystemTag(propKey, tagType, rawName) {
    var name = String(rawName || '').trim();
    change(function () {
      if (!name) {
        model[propKey] = '';
        pruneUnusedTags();
        return;
      }
      if (!findTag(name)) {
        model.tags.push({ name: name, type: tagType, writable: false });
      }
      model[propKey] = name;
      pruneUnusedTags();
    }, null, { tags: true, check: true });
  }
  if ($('pSoundTag')) $('pSoundTag').addEventListener('change', function () { setSystemTag('soundTag', 'bool', $('pSoundTag').value); });
  if ($('pNotifyTag')) $('pNotifyTag').addEventListener('change', function () { setSystemTag('notifyTag', 'string', $('pNotifyTag').value); });
  $('pRows').addEventListener('change', function () {
    var v = parseInt($('pRows').value, 10);
    if (!isFinite(v)) { $('pRows').value = String(gridRows()); return; }
    v = Math.max(16, Math.min(48, v));
    $('pRows').value = String(v);
    change(function () { model.grid = model.grid || { cols: CL.COLS, rows: CL.ROWS, cell: CL.CELL }; model.grid.rows = v; }, 'rows', { pageFields: true, check: true });
  });
  if ($('pPages')) $('pPages').addEventListener('change', function () {
    var list = $('pPages').value.split(';').map(function (s) { return s.trim(); }).filter(Boolean);
    if (!list.length) { $('pPages').value = model.pages.join('; '); return; }
    change(function () {
      model.pages = list;
      model.pageCards = list.map(function (_, pi) {
        return Array.isArray(model.pageCards[pi]) && model.pageCards[pi].length ? model.pageCards[pi] : ['Карточка 1'];
      });
      model.widgets.forEach(function (w) {
        if (w.page >= list.length) w.page = list.length - 1;
        var mc = model.pageCards[w.page].length - 1;
        if ((w.card | 0) > mc) w.card = mc;
      });
      model.tags.forEach(function (t) { if (isNum(t.page) && t.page >= list.length) t.page = list.length - 1; });
      if (curPage >= list.length) curPage = list.length - 1;
    }, null, { tags: true, tabs: true, check: true });
  });

  function uniqueTagName(base) {
    var n = 1, names = model.tags.map(function (t) { return t.name; });
    while (names.indexOf(base + n) >= 0) n++;
    return base + n;
  }
  function findTag(name) {
    for (var i = 0; i < model.tags.length; i++) if (model.tags[i].name === name) return model.tags[i];
    return null;
  }
  function pruneUnusedTags() {
    var used = {};
    model.widgets.forEach(function (w) {
      var b = w.bind || {};
      Object.keys(b).forEach(function (k) { if (b[k]) used[b[k]] = 1; });
    });
    if (model.soundTag) used[model.soundTag] = 1;
    if (model.notifyTag) used[model.notifyTag] = 1;
    model.tags = model.tags.filter(function (t) { return !!used[t.name]; });
  }
  function renameTag(from, to) {
    model.widgets.forEach(function (w) { Object.keys(w.bind).forEach(function (k) { if (w.bind[k] === from) w.bind[k] = to; }); });
  }
  function tagPageIndex(t) {
    if (t && isNum(t.page) && t.page >= 0 && t.page < model.pages.length) return t.page | 0;
    for (var i = 0; i < model.widgets.length; i++) {
      var w = model.widgets[i], b = w.bind || {}, keys = Object.keys(b);
      for (var j = 0; j < keys.length; j++) {
        if (b[keys[j]] === t.name) return Math.max(0, Math.min(model.pages.length - 1, w.page | 0));
      }
    }
    return -1;
  }
  function tagMetaText(t) {
    var tp = t.type === 'bool' ? 'bool' : t.type === 'string' ? 'строка' : (t.cType === 'int' ? 'int' : 'float');
    return tp + (t.writable ? ' · RW' : '');
  }
  function deleteTagAt(idx) {
    var t = model.tags[idx];
    if (!t) return;
    change(function () {
      model.tags.splice(idx, 1);
      model.widgets.forEach(function (w) { Object.keys(w.bind).forEach(function (k) { if (w.bind[k] === t.name) delete w.bind[k]; }); });
    });
    if ($('propsDlg').open && propsId && find(propsId)) renderPropsDialog();
  }
  var tagGroupOpen = {};
  function renderTags() {
    syncSystemTagSelects();
    var box = $('tags');
    box.textContent = '';
    $('tagCount').textContent = String(model.tags.length);
    if (!model.tags.length) {
      box.appendChild(el('div', 'ed-empty', 'Тегов нет. Нажмите +, чтобы создать тег.'));
      return;
    }
    var buckets = {};
    model.tags.forEach(function (t, idx) {
      var p = tagPageIndex(t);
      (buckets[p] = buckets[p] || []).push({ tag: t, idx: idx });
    });
    var order = [];
    for (var pi = 0; pi < model.pages.length; pi++) {
      if (buckets[pi] && buckets[pi].length) order.push({ key: pi, title: model.pages[pi] });
    }
    if (buckets[-1] && buckets[-1].length) order.push({ key: -1, title: 'Общие' });

    order.forEach(function (grp) {
      var det = el('details', 'ed-taggrp');
      det.open = tagGroupOpen[grp.key] !== false;
      det.addEventListener('toggle', function () { tagGroupOpen[grp.key] = det.open; });
      var sum = el('summary', 'ed-taggrp-h');
      sum.appendChild(el('span', 'ed-taggrp-t', grp.title));
      sum.appendChild(el('span', 'ed-cnt', String(buckets[grp.key].length)));
      det.appendChild(sum);

      var list = el('div', 'ed-taggrp-list');
      buckets[grp.key].forEach(function (entry) {
        var t = entry.tag, idx = entry.idx;
        var row = el('div', 'ed-tagrow');
        var btn = el('button', 'ed-tagbtn');
        btn.type = 'button';
        var lim = t.type === 'number' && (isNum(t.min) || isNum(t.max))
          ? ' [' + (isNum(t.min) ? t.min : '−∞') + '..' + (isNum(t.max) ? t.max : '+∞') + ']'
          : '';
        btn.title = t.name + ' (' + tagMetaText(t) + lim + ') — настроить';
        btn.appendChild(el('span', 'ed-tagname', t.name));
        btn.appendChild(el('span', 'ed-tagmeta', tagMetaText(t)));
        btn.addEventListener('click', function () { openTagDialog({ editIndex: idx }); });

        var del = el('button', 'ed-tag-del', '✕');
        del.type = 'button';
        del.title = 'Удалить тег «' + t.name + '»';
        del.setAttribute('aria-label', 'Удалить тег ' + t.name);
        del.addEventListener('click', function () { deleteTagAt(idx); });

        row.appendChild(btn);
        row.appendChild(del);
        list.appendChild(row);
      });
      det.appendChild(list);
      box.appendChild(det);
    });
  }
  $('bAddTag').addEventListener('click', function (e) {
    e.preventDefault();
    openTagDialog({
      defaultName: uniqueTagName('Tag'),
      defaultType: 'number',
      defaultWritable: false,
      defaultPage: curPage >= 0 ? curPage : 0
    });
  });

  // ---------- modal tag config dialog ----------
  var tagDlgState = null;
  function syncTagLimits() {
    $('tagLimits').hidden = $('tagType').value !== 'number';
  }
  $('tagType').addEventListener('change', syncTagLimits);
  $('tagName').addEventListener('input', function () { $('tagErr').hidden = true; });
  $('tagClose').addEventListener('click', function () { tagDlgState = null; $('tagDlg').close(); });
  $('tagCancel').addEventListener('click', function () { tagDlgState = null; $('tagDlg').close(); });
  $('tagDel').addEventListener('click', function () {
    if (!tagDlgState || !isNum(tagDlgState.editIndex)) return;
    var idx = tagDlgState.editIndex;
    tagDlgState = null;
    $('tagDlg').close();
    deleteTagAt(idx);
  });
  $('tagForm').addEventListener('submit', function (e) {
    e.preventDefault();
    if (!tagDlgState) return;
    var name = $('tagName').value.trim();
    if (!name) {
      $('tagErr').textContent = 'Введите имя тега';
      $('tagErr').hidden = false;
      $('tagName').focus();
      return;
    }
    var editIdx = tagDlgState.editIndex;
    var dup = model.tags.some(function (o, i) { return i !== editIdx && o.name === name; });
    if (dup) {
      $('tagErr').textContent = 'Тег с таким именем уже существует';
      $('tagErr').hidden = false;
      $('tagName').focus();
      return;
    }
    var prevTag = isNum(editIdx) ? model.tags[editIdx] : null;
    var type = $('tagType').value;
    var writable = $('tagWritable').checked;
    var pageVal = parseInt($('tagPage').value, 10);
    var nextTag = { name: name, type: type, writable: writable };
    if (prevTag && prevTag.outputOnly) nextTag.outputOnly = true;
    if (prevTag && prevTag._crabId) nextTag._crabId = prevTag._crabId;
    if (isFinite(pageVal) && pageVal >= 0 && pageVal < model.pages.length) nextTag.page = pageVal;
    if (type === 'number') {
      if (prevTag && prevTag.cType) nextTag.cType = prevTag.cType;
      var mn = parseFloat($('tagMin').value);
      var mx = parseFloat($('tagMax').value);
      if (isFinite(mn)) nextTag.min = mn;
      if (isFinite(mx)) nextTag.max = mx;
    }
    var widgetId = tagDlgState.widgetId;
    var slotKey = tagDlgState.slotKey;
    change(function () {
      if (isNum(editIdx) && model.tags[editIdx]) {
        var oldName = model.tags[editIdx].name;
        if (oldName !== name) renameTag(oldName, name);
        model.tags[editIdx] = nextTag;
      } else {
        model.tags.push(nextTag);
        if (widgetId && slotKey) {
          var w = find(widgetId);
          if (w) w.bind[slotKey] = name;
        }
      }
    }, null, { tags: true, check: true });
    tagDlgState = null;
    $('tagDlg').close();
    if ($('propsDlg').open && propsId && find(propsId)) renderPropsDialog();
  });

  function openTagDialog(opts) {
    opts = opts || {};
    var pgSel = $('tagPage');
    pgSel.textContent = '';
    model.pages.forEach(function (nm, pi) {
      var o = el('option', '', nm);
      o.value = String(pi);
      pgSel.appendChild(o);
    });
    var commonOpt = el('option', '', 'Общие (без страницы)');
    commonOpt.value = '-1';
    pgSel.appendChild(commonOpt);

    $('tagErr').hidden = true;
    if (isNum(opts.editIndex)) {
      var t = model.tags[opts.editIndex];
      if (!t) return;
      tagDlgState = { editIndex: opts.editIndex };
      $('tagDlgTitle').textContent = 'Настройка тега';
      $('tagSave').textContent = 'Сохранить';
      $('tagDel').hidden = false;
      $('tagCtx').hidden = true;
      $('tagName').value = t.name;
      $('tagType').value = t.type;
      $('tagWritable').checked = !!t.writable;
      $('tagMin').value = isNum(t.min) ? String(t.min) : '';
      $('tagMax').value = isNum(t.max) ? String(t.max) : '';
      pgSel.value = isNum(t.page) ? String(t.page) : String(tagPageIndex(t));
    } else {
      tagDlgState = { widgetId: opts.widgetId || null, slotKey: opts.slotKey || null };
      $('tagDlgTitle').textContent = 'Новый тег';
      $('tagSave').textContent = opts.widgetId ? 'Создать и привязать' : 'Создать';
      $('tagDel').hidden = true;
      if (opts.widgetId) {
        var w = find(opts.widgetId), def = w && CL.widgets[w.type];
        $('tagCtx').textContent = 'Для виджета «' + (def ? def.title : w ? w.type : opts.widgetId) + '» · слот «' + (opts.slotLabel || opts.slotKey) + '»';
        $('tagCtx').hidden = false;
      } else {
        $('tagCtx').hidden = true;
      }
      $('tagName').value = opts.defaultName || uniqueTagName('Tag');
      $('tagType').value = opts.defaultType || 'number';
      $('tagWritable').checked = !!opts.defaultWritable;
      $('tagMin').value = isNum(opts.defaultMin) ? String(opts.defaultMin) : '';
      $('tagMax').value = isNum(opts.defaultMax) ? String(opts.defaultMax) : '';
      var defPage = isNum(opts.defaultPage) && opts.defaultPage >= 0 && opts.defaultPage < model.pages.length ? opts.defaultPage : -1;
      pgSel.value = String(defPage);
    }
    syncTagLimits();
    if (!$('tagDlg').open) $('tagDlg').showModal();
    $('tagName').focus();
    $('tagName').select();
  }

  // ---------- right panel: palette + unplaced + validation ----------
  function sortedManifests() {
    return CL.getManifests(hostCfg).slice().sort(function (a, b) { return a.title.localeCompare(b.title, 'ru'); });
  }
  function renderPalette() {
    var box = $('palette'), list = sortedManifests();
    box.textContent = '';
    $('palCount').textContent = String(list.length);
    list.forEach(function (d) {
      var b = el('button', 'ed-palitem');
      b.type = 'button';
      b.draggable = true;
      b.title = (d.description ? d.description + '\n' : '') + 'Перетащите на страницу или дважды щёлкните.';
      var ic = el('span', 'ed-palicon');
      ic.innerHTML = d.iconSvg || '';
      b.appendChild(ic);
      b.appendChild(el('span', 'ed-palname', d.title));
      b.addEventListener('dragstart', function (e) {
        e.dataTransfer.setData('text/plain', 'type:' + d.type);
        e.dataTransfer.effectAllowed = 'copy';
      });
      b.addEventListener('dblclick', function () { addWidget(d.type); });
      box.appendChild(b);
    });
  }
  function renderUnplaced() {
    var items = model.widgets.filter(function (w) { return w.placed === false; });
    $('unplacedCard').hidden = !items.length;
    $('unplacedCount').textContent = String(items.length);
    var box = $('unplaced');
    box.textContent = '';
    items.forEach(function (w) {
      var d = CL.widgets[w.type];
      var b = el('button', 'ed-palitem');
      b.type = 'button';
      b.draggable = true;
      b.title = 'Перетащите на страницу или щёлкните, чтобы разместить';
      var ic = el('span', 'ed-palicon');
      ic.innerHTML = (d && CL.ICONS[d.icon || d.type]) || '';
      b.appendChild(ic);
      b.appendChild(el('span', 'ed-palname', (w.props && w.props.label) || w.id));
      b.appendChild(el('span', 'ed-paltype', d ? d.title : w.type));
      b.addEventListener('dragstart', function (e) {
        e.dataTransfer.setData('text/plain', 'unplaced:' + w.id);
        e.dataTransfer.effectAllowed = 'move';
      });
      b.addEventListener('click', function () { placeWidget(w.id); });
      box.appendChild(b);
    });
  }
  function renderCheck() {
    var errs = CL.validate(model), box = $('checkList');
    box.textContent = '';
    $('errBadge').hidden = !errs.length;
    $('errBadge').textContent = String(errs.length);
    if (!errs.length) {
      box.appendChild(el('div', 'ed-ok', 'Ошибок нет'));
      return;
    }
    errs.forEach(function (msg) {
      var b = el('button', 'ed-chk', msg);
      b.type = 'button';
      b.addEventListener('click', function () {
        var m = msg.match(/^Виджет ([^:\s(]+)/);
        if (m && find(m[1])) openProps(m[1]);
      });
      box.appendChild(b);
    });
  }
  function setRightTab(which) {
    var isCheck = which === 'check';
    $('tabWidgets').classList.toggle('on', !isCheck);
    $('tabCheck').classList.toggle('on', isCheck);
    $('paneWidgets').hidden = isCheck;
    $('paneCheck').hidden = !isCheck;
  }
  $('tabWidgets').addEventListener('click', function () { setRightTab('widgets'); });
  $('tabCheck').addEventListener('click', function () { setRightTab('check'); });
  $('footErr').addEventListener('click', function () { setRightTab('check'); });

  function syncFooter() {
    var errs = CL.validate(model);
    $('footTitle').textContent = model.title;
    $('footCounts').textContent = 'Виджетов: ' + model.widgets.length;
    var fe = $('footErr');
    fe.textContent = errs.length ? 'Ошибок: ' + errs.length : 'Ошибок нет';
    fe.classList.toggle('has-err', errs.length > 0);
  }

  // ---------- widget placement & cards ----------
  function gridCols() { return (model.grid && model.grid.cols) || CL.COLS; }
  function gridRows() { return (model.grid && model.grid.rows) || CL.ROWS; }
  function gridCell() { return (model.grid && model.grid.cell) || CL.CELL; }
  function snapVal(v, free) {
    if (!free) return Math.round(v);
    var c = gridCell();
    return Math.round(v * c) / c;
  }
  function cardsOn(p) { return (model.pageCards && model.pageCards[p]) || ['Карточка 1']; }
  function uid(type) {
    var n = 1;
    while (find(type + '_' + n)) n++;
    return type + '_' + n;
  }
  function isFree(x, y, w, h, page, card, ignore, layer) {
    var cols = gridCols(), rows = gridRows(), lay = layer | 0, EPS = 1e-6;
    if (x < -EPS || y < -EPS || x + w > cols + EPS || y + h > rows + EPS) return false;
    for (var i = 0; i < model.widgets.length; i++) {
      var o = model.widgets[i];
      if (o.id === ignore || o.placed === false || (o.page | 0) !== page || (o.card | 0) !== card) continue;
      if ((o.layer | 0) !== lay) continue;
      if (x < o.x + o.w - EPS && x + w > o.x + EPS && y < o.y + o.h - EPS && y + h > o.y + EPS) return false;
    }
    return true;
  }
  function maxResize(x, y, curW, curH, targetW, targetH, page, card, id, layer, cols, rows) {
    var lay = layer | 0, EPS = 1e-6, mw = cols - x, mh = rows - y;
    for (var i = 0; i < model.widgets.length; i++) {
      var o = model.widgets[i];
      if (o.id === id || o.placed === false || (o.page | 0) !== page || (o.card | 0) !== card || (o.layer | 0) !== lay) continue;
      if (y < o.y + o.h - EPS && y + curH > o.y + EPS && o.x >= x + curW - EPS) mw = Math.min(mw, o.x - x);
    }
    var w = Math.min(targetW, Math.max(curW, mw));
    for (var j = 0; j < model.widgets.length; j++) {
      var o2 = model.widgets[j];
      if (o2.id === id || o2.placed === false || (o2.page | 0) !== page || (o2.card | 0) !== card || (o2.layer | 0) !== lay) continue;
      if (x < o2.x + o2.w - EPS && x + w > o2.x + EPS && o2.y >= y + curH - EPS) mh = Math.min(mh, o2.y - y);
    }
    var h = Math.min(targetH, Math.max(curH, mh));
    return { w: w, h: h };
  }
  function findFreeInCard(w, h, page, card, layer) {
    var cols = gridCols(), rows = gridRows();
    for (var y = 0; y + h <= rows; y++) {
      for (var x = 0; x + w <= cols; x++) {
        if (isFree(x, y, w, h, page, card, null, layer)) return { card: card, x: x, y: y };
      }
    }
    return null;
  }
  function findFree(w, h, page, preferCard, layer) {
    var cards = cardsOn(page), order = [];
    var start = isNum(preferCard) ? Math.max(0, Math.min(cards.length - 1, preferCard | 0)) : 0;
    order.push(start);
    for (var ci = 0; ci < cards.length; ci++) if (ci !== start) order.push(ci);
    for (var k = 0; k < order.length; k++) {
      var hit = findFreeInCard(w, h, page, order[k], layer);
      if (hit) return hit;
    }
    return null;
  }
  function resolvePlacement(w, h, page, gx, gy, gcard, layer) {
    var cols = gridCols(), rows = gridRows();
    var ww = Math.min(cols, w), wh = Math.min(rows, h);
    var cards = cardsOn(page);
    if (isNum(gx) && isNum(gy)) {
      var card = isNum(gcard) ? Math.max(0, Math.min(cards.length - 1, gcard | 0)) : (panel.activeCard | 0);
      var x = Math.max(0, Math.min(cols - ww, gx | 0));
      var y = Math.max(0, Math.min(rows - wh, gy | 0));
      for (var yy = y; yy + wh <= rows; yy++) {
        if (isFree(x, yy, ww, wh, page, card, null, layer)) return { card: card, x: x, y: yy, addCard: false };
      }
      var inCard = findFreeInCard(ww, wh, page, card, layer);
      if (inCard) return { card: inCard.card, x: inCard.x, y: inCard.y, addCard: false };
    }
    var pos = findFree(ww, wh, page, isNum(gcard) ? gcard : panel.activeCard, layer);
    if (pos) return { card: pos.card, x: pos.x, y: pos.y, addCard: false };
    return { card: cards.length, x: 0, y: 0, addCard: true };
  }
  function createWidgetTags(def, widgetId, page, props) {
    var b = {};
    var basePrefix = widgetId.replace(/_\d+$/, '') || 'tag';
    def.tags.forEach(function (s) {
      if (s.optional) return;
      var base = s.key === 'value' ? basePrefix : basePrefix + '_' + s.key;
      var name = uniqueTagName(base);
      var t = {
        name: name,
        type: s.types[0] || 'number',
        writable: !!s.writable,
        outputOnly: false,
        page: page
      };
      if (t.type === 'number') {
        if (def.dynamicTags) {
          t.cType = 'float';
          if (CL.singleIdTag) t._crabId = t.name;
        }
        if (isNum(props && props.min)) t.min = props.min;
        if (isNum(props && props.max)) t.max = props.max;
      }
      model.tags.push(t);
      b[s.key] = name;
    });
    return b;
  }
  function addWidget(type, gx, gy, gcard) {
    type = CL.resolveType(type);
    var d = CL.widgets[type];
    if (!d) return null;
    if (curPage < 0) curPage = 0;
    var pl = resolvePlacement(d.size.w, d.size.h, curPage, gx, gy, gcard, d.defaultLayer | 0);
    var id = uid(type);
    var props = CL.defaultProps(type);
    change(function () {
      if (pl.addCard) model.pageCards[curPage].push('Карточка ' + (model.pageCards[curPage].length + 1));
      model.widgets.push({
        id: id, type: type, page: curPage, card: pl.card, placed: true,
        x: pl.x, y: pl.y, w: Math.min(gridCols(), d.size.w), h: Math.min(gridRows(), d.size.h),
        layer: d.defaultLayer | 0, color: '', back: '',
        bind: createWidgetTags(d, id, curPage, props), props: props
      });
    }, null, { tags: true });
    if (pl.addCard) toast('Добавлена новая карточка');
    panel.setCard(pl.card, true);
    select(id);
    if (!edit) setView({ edit: true });
    return id;
  }
  function placeWidget(id, gx, gy, gcard) {
    var w = find(id);
    if (!w) return;
    if (curPage < 0) curPage = 0;
    var pl = resolvePlacement(w.w, w.h, curPage, gx, gy, gcard, w.layer | 0);
    change(function () {
      if (pl.addCard) model.pageCards[curPage].push('Карточка ' + (model.pageCards[curPage].length + 1));
      w.placed = true; w.page = curPage; w.card = pl.card; w.x = pl.x; w.y = pl.y;
    });
    if (pl.addCard) toast('Добавлена новая карточка');
    panel.setCard(pl.card, true);
    select(w.id);
    if (!edit) setView({ edit: true });
  }
  function addCard() {
    if (curPage < 0) curPage = 0;
    var cards = cardsOn(curPage);
    var name = 'Карточка ' + (cards.length + 1);
    change(function () { model.pageCards[curPage].push(name); }, null, { check: true });
    panel.setCard(model.pageCards[curPage].length - 1, true);
  }
  function startRenameCard(titleEl, ci) {
    var old = model.pageCards[curPage][ci] || '', inp = el('input', 'ed-card-ren');
    inp.value = old;
    titleEl.textContent = '';
    titleEl.appendChild(inp);
    inp.focus(); inp.select();
    var done = false;
    function commit(ok) {
      if (done) return; done = true;
      var v = inp.value.trim();
      if (ok && v !== old) change(function () { model.pageCards[curPage][ci] = v; }, null, {});
      else refresh({});
    }
    inp.addEventListener('blur', function () { commit(true); });
    inp.addEventListener('keydown', function (e) {
      if (e.key === 'Enter') { e.preventDefault(); commit(true); }
      else if (e.key === 'Escape') { e.preventDefault(); commit(false); }
    });
  }
  function moveCard(from, to) {
    var cards = cardsOn(curPage);
    if (to < 0 || to >= cards.length || from === to) return;
    change(function () {
      var nm = model.pageCards[curPage].splice(from, 1)[0];
      model.pageCards[curPage].splice(to, 0, nm);
      model.widgets.forEach(function (w) {
        if (w.page !== curPage) return;
        if (w.card === from) w.card = to;
        else if (from < to && w.card > from && w.card <= to) w.card--;
        else if (to < from && w.card >= to && w.card < from) w.card++;
      });
    }, null, { check: true });
    panel.setCard(to, true);
  }
  function deleteCard(ci) {
    var cards = cardsOn(curPage);
    if (cards.length <= 1) { toast('На странице должна остаться хотя бы одна карточка'); return; }
    var count = model.widgets.filter(function (w) { return w.page === curPage && (w.card | 0) === ci; }).length;
    if (count && !confirm('Удалить карточку «' + (cards[ci] || ('Карточка ' + (ci + 1))) + '» и ' + count + ' виджет(ов) на ней?')) return;
    change(function () {
      model.pageCards[curPage].splice(ci, 1);
      model.widgets = model.widgets.filter(function (w) { return !(w.page === curPage && (w.card | 0) === ci); });
      model.widgets.forEach(function (w) { if (w.page === curPage && (w.card | 0) > ci) w.card--; });
      pruneUnusedTags();
      if (sel && !find(sel)) sel = null;
    }, null, { unplaced: true, tags: true, check: true });
  }

  // ---------- page tabs ----------
  function goPage(i) {
    curPage = i;
    sel = null;
    panel.setPage(i);
    decorate();
    renderTabs();
  }
  $('stage').addEventListener('pagechange', function (e) {
    curPage = e.detail.page;
    sel = null;
    decorate();
    renderTabs();
  });

  function renderTabs() {
    var box = $('tabs');
    box.textContent = '';
    model.pages.forEach(function (name, i) {
      var b = el('button', 'ed-tab' + (i === curPage ? ' on' : ''), name);
      b.type = 'button';
      b.setAttribute('role', 'tab');
      b.setAttribute('aria-selected', i === curPage ? 'true' : 'false');
      b.addEventListener('click', function () { goPage(i); });
      b.addEventListener('dblclick', function (e) { e.stopPropagation(); startRenameTab(b, i); });
      b.addEventListener('contextmenu', function (e) { e.preventDefault(); openTabMenu(i, e.clientX, e.clientY); });
      box.appendChild(b);
    });
    var add = el('button', 'ed-tab-add', '+');
    add.type = 'button';
    add.title = 'Добавить страницу';
    add.addEventListener('click', function () {
      var name = 'Страница ' + (model.pages.length + 1);
      change(function () {
        model.pages.push(name);
        model.pageCards.push(['Карточка 1']);
        curPage = model.pages.length - 1;
      }, null, { pageFields: true, tabs: true });
    });
    box.appendChild(add);
  }
  function startRenameTab(btn, idx) {
    var old = model.pages[idx], inp = el('input');
    inp.value = old;
    btn.textContent = '';
    btn.appendChild(inp);
    inp.focus(); inp.select();
    var done = false;
    function commit(ok) {
      if (done) return; done = true;
      var v = inp.value.trim();
      if (ok && v && v !== old) change(function () { model.pages[idx] = v; }, null, { pageFields: true, tabs: true, tags: true });
      else renderTabs();
    }
    inp.addEventListener('blur', function () { commit(true); });
    inp.addEventListener('keydown', function (e) {
      if (e.key === 'Enter') { e.preventDefault(); commit(true); }
      else if (e.key === 'Escape') { e.preventDefault(); commit(false); }
    });
  }
  function movePage(from, to) {
    if (to < 0 || to >= model.pages.length || from === to) return;
    change(function () {
      var name = model.pages.splice(from, 1)[0];
      model.pages.splice(to, 0, name);
      var pc = model.pageCards.splice(from, 1)[0];
      model.pageCards.splice(to, 0, pc || ['Карточка 1']);
      model.widgets.forEach(function (w) {
        if (w.page === from) w.page = to;
        else if (from < to && w.page > from && w.page <= to) w.page--;
        else if (to < from && w.page >= to && w.page < from) w.page++;
      });
      model.tags.forEach(function (t) {
        if (!isNum(t.page)) return;
        if (t.page === from) t.page = to;
        else if (from < to && t.page > from && t.page <= to) t.page--;
        else if (to < from && t.page >= to && t.page < from) t.page++;
      });
      if (curPage === from) curPage = to;
    }, null, { pageFields: true, tabs: true, tags: true, check: true });
  }
  function deletePage(idx) {
    if (model.pages.length <= 1) { toast('Должна остаться хотя бы одна страница'); return; }
    var count = model.widgets.filter(function (w) { return w.page === idx; }).length;
    if (count && !confirm('Удалить страницу «' + model.pages[idx] + '» и ' + count + ' виджет(ов) на ней?')) return;
    change(function () {
      model.pages.splice(idx, 1);
      model.pageCards.splice(idx, 1);
      model.widgets = model.widgets.filter(function (w) { return w.page !== idx; });
      model.widgets.forEach(function (w) { if (w.page > idx) w.page--; });
      pruneUnusedTags();
      model.tags.forEach(function (t) {
        if (!isNum(t.page)) return;
        if (t.page === idx) delete t.page;
        else if (t.page > idx) t.page--;
      });
      if (curPage >= model.pages.length) curPage = model.pages.length - 1;
      sel = null;
    });
  }
  function positionContextMenu(m, x, y) {
    m.hidden = false;
    var mr = m.getBoundingClientRect();
    m.style.left = Math.max(8, Math.min(window.innerWidth - mr.width - 8, x)) + 'px';
    m.style.top = Math.max(8, Math.min(window.innerHeight - mr.height - 8, y)) + 'px';
  }
  function openTabMenu(idx, x, y) {
    var m = $('tabMenu');
    m.className = 'ed-menu';
    m.textContent = '';
    function item(lbl, fn, disabled) {
      var b = el('button', '', lbl);
      b.type = 'button'; b.disabled = !!disabled;
      b.addEventListener('click', function () { m.hidden = true; fn(); });
      m.appendChild(b);
    }
    item('Переименовать', function () {
      var tab = $('tabs').children[idx];
      if (tab) startRenameTab(tab, idx);
    });
    item('Сдвинуть влево', function () { movePage(idx, idx - 1); }, idx === 0);
    item('Сдвинуть вправо', function () { movePage(idx, idx + 1); }, idx === model.pages.length - 1);
    m.appendChild(el('hr'));
    item('Удалить страницу', function () { deletePage(idx); }, model.pages.length <= 1);
    positionContextMenu(m, x, y);
  }
  function openStageMenu(x, y, widgetId) {
    var m = $('tabMenu');
    m.className = 'ed-menu ed-ctxmenu';
    m.textContent = '';
    var cell = cellAt(x, y);
    var gx = cell ? cell.x : undefined, gy = cell ? cell.y : undefined, gcard = cell ? cell.card : undefined;

    function addAct(lbl, fn, cls) {
      var b = el('button', cls || '', lbl);
      b.type = 'button';
      b.addEventListener('click', function () { m.hidden = true; fn(); });
      m.appendChild(b);
    }

    var w = widgetId && find(widgetId);
    if (w) {
      select(w.id);
      m.appendChild(el('div', 'ed-menu-h', 'Виджет'));
      addAct('Свойства…', function () { openProps(w.id); });
      addAct('Дублировать', function () { duplicateSel(); });
      addAct('Убрать с сетки', function () {
        change(function () { w.placed = false; });
        select(null);
      });
      addAct('Удалить', function () { deleteSel(); }, 'ed-ctx-del');
      m.appendChild(el('hr'));
    }

    function addWidgetItem(iconSvg, label, onClick) {
      var b = el('button', 'ed-ctx-item');
      b.type = 'button';
      var ic = el('span', 'ed-palicon');
      ic.innerHTML = iconSvg || '';
      b.appendChild(ic);
      b.appendChild(el('span', 'ed-palname', label));
      b.addEventListener('click', function () { m.hidden = true; onClick(); });
      m.appendChild(b);
    }

    var unplaced = model.widgets.filter(function (u) { return u.placed === false; });
    if (unplaced.length) {
      m.appendChild(el('div', 'ed-menu-h', 'Не размещённые'));
      unplaced.forEach(function (u) {
        var ud = CL.widgets[u.type];
        addWidgetItem(
          ud && ud.iconSvg,
          (u.props && u.props.label) || (ud ? ud.title : u.type),
          function () { placeWidget(u.id, gx, gy, gcard); }
        );
      });
      m.appendChild(el('hr'));
    }

    m.appendChild(el('div', 'ed-menu-h', 'Вставить виджет'));
    sortedManifests().forEach(function (d) {
      addWidgetItem(d.iconSvg, d.title, function () { addWidget(d.type, gx, gy, gcard); });
    });

    positionContextMenu(m, x, y);
  }
  document.addEventListener('pointerdown', function (e) {
    if (!$('tabMenu').hidden && !$('tabMenu').contains(e.target)) $('tabMenu').hidden = true;
  });
  $('area').addEventListener('scroll', function () {
    if (!$('tabMenu').hidden) $('tabMenu').hidden = true;
  });

  // ---------- modal widget properties dialog ----------
  function toHex6(s, fb) {
    if (typeof s !== 'string') return fb;
    var m = s.trim().match(/^#([0-9a-f]{3}|[0-9a-f]{6})$/i);
    if (!m) return fb;
    var h = m[1];
    if (h.length === 3) h = h[0] + h[0] + h[1] + h[1] + h[2] + h[2];
    return '#' + h.toLowerCase();
  }
  function colorControl(val, fb, onChange) {
    var wrap = el('span', 'ed-clr');
    var pick = el('input', 'ed-clrpick'); pick.type = 'color'; pick.setAttribute('list', 'clColorPalette');
    pick.title = 'Выбрать цвет из палитры';
    var txt = el('input', 'ed-clrtxt'); txt.type = 'text'; txt.placeholder = 'авто'; txt.autocomplete = 'off';
    var clr = el('button', 'ed-clrclr', '\u2715'); clr.type = 'button'; clr.title = 'Сбросить цвет';
    function syncUi(v) {
      var s = (v || '').trim();
      if (document.activeElement !== txt) txt.value = s;
      pick.value = toHex6(s, fb);
      pick.classList.toggle('is-empty', !s);
      clr.hidden = !s;
    }
    syncUi(val);
    pick.addEventListener('input', function () { syncUi(pick.value); onChange(pick.value); });
    txt.addEventListener('input', function () {
      var v = txt.value.trim();
      pick.value = toHex6(v, fb);
      pick.classList.toggle('is-empty', !v);
      clr.hidden = !v;
      onChange(v);
    });
    clr.addEventListener('click', function () { txt.value = ''; syncUi(''); onChange(''); });
    wrap.appendChild(pick); wrap.appendChild(txt); wrap.appendChild(clr);
    return wrap;
  }
  function field(label, input, inline) {
    var isCtrlWrap = input && (input.tagName === 'SPAN' || input.tagName === 'DIV');
    var d = el(isCtrlWrap ? 'div' : 'label', 'ed-f' + (inline ? ' inline' : ''));
    var fl = el('span', 'ed-fl', label);
    fl.title = label;
    d.appendChild(fl); d.appendChild(input);
    return d;
  }
  function numInput(val, on, attrs) {
    var i = el('input'); i.type = 'number'; i.step = 'any';
    if (isNum(val)) i.value = val;
    Object.keys(attrs || {}).forEach(function (k) { i[k] = attrs[k]; });
    i.addEventListener('input', function () { on(i.value === '' ? undefined : parseFloat(i.value)); });
    return i;
  }
  function select(id) {
    sel = id;
    (panel.grids || []).forEach(function (g) {
      Array.prototype.forEach.call(g.children, function (it) { it.classList.toggle('ed-sel', it.dataset.id === id); });
    });
  }
  function openProps(id) {
    var w = find(id);
    if (!w) return;
    if (w.placed !== false && curPage !== w.page) goPage(w.page);
    select(w.id);
    propsId = w.id;
    renderPropsDialog();
    if (!$('propsDlg').open) $('propsDlg').showModal();
  }
  function renderTrendTags(body, w, singleIdTag) {
    body.appendChild(el('div', 'ed-sec', 'Сигнал / Пин блока'));
    // A host refresh can replace the model while the dialog retains focus.
    // Event handlers must resolve the live widget, not the captured object.
    function activeTrend(key, expected) {
      var live = propsId && find(propsId);
      if (!live || live.type !== 'trend' || !live.bind) return null;
      if (key && (live.bind[key] || '') !== expected) return null;
      return live;
    }
    CL.tagSpecs(w).forEach(function (s) {
      var curBound = w.bind[s.key] || '';
      var tag = curBound ? findTag(curBound) : null;
      var primary = s.key === 'value';
      var renameWidget = singleIdTag && primary;
      var row = el('div', 'ed-bindrow ed-trend-bindrow');
      var nameIn = el('input');
      nameIn.type = 'text';
      nameIn.value = curBound;
      nameIn.placeholder = 'Имя пина';
      nameIn.dataset.tagKey = s.key;
      nameIn.setAttribute('aria-label', s.label);
      nameIn.addEventListener('change', function () {
        var live = activeTrend(s.key, curBound);
        if (!live) { renderPropsDialog(); return; }
        var nextName = nameIn.value.trim();
        if (!nextName) {
          nameIn.value = live.bind[s.key] || '';
          toast('Имя пина не может быть пустым');
          return;
        }
        var existing = findTag(nextName);
        if ((existing && nextName !== live.bind[s.key]) || (singleIdTag && nextName !== live.id && find(nextName))) {
          nameIn.value = live.bind[s.key] || '';
          toast('Пин «' + nextName + '» уже занят');
          return;
        }
        change(function () {
          if (renameWidget) { live.id = nextName; sel = nextName; propsId = nextName; }
          var prev = live.bind[s.key] || '';
          var t = prev ? findTag(prev) : null;
          if (t) {
            // Keep the original CrabLogic identity: the bridge renames the
            // corresponding logical pin without re-creating its wires.
            t.name = nextName;
            renameTag(prev, nextName);
          } else {
            var nextTag = { name: nextName, type: 'number', cType: 'float', writable: false, outputOnly: false, page: live.page };
            if (singleIdTag) nextTag._crabId = nextName;
            model.tags.push(nextTag);
            live.bind[s.key] = nextName;
          }
        }, null, { unplaced: renameWidget, tags: true, check: true });
        if (renameWidget) select(nextName);
        renderPropsDialog();
      });
      row.appendChild(nameIn);
      var typeSel = el('select');
      typeSel.setAttribute('aria-label', 'Тип ' + s.label);
      [['bool', 'Bool'], ['int', 'Int'], ['float', 'Float']].forEach(function (pair) {
        var o = el('option', '', pair[1]); o.value = pair[0]; typeSel.appendChild(o);
      });
      typeSel.value = CL.trendTagType(tag);
      typeSel.disabled = !tag;
      typeSel.addEventListener('change', function () {
        var live = activeTrend(s.key, curBound);
        var liveTag = live && findTag(live.bind[s.key]);
        if (!liveTag) { renderPropsDialog(); return; }
        change(function () { CL.setTrendTagType(liveTag, typeSel.value); }, null, { tags: true, check: true });
        renderPropsDialog();
      });
      row.appendChild(typeSel);
      if (CL.trendTagKeys(w.bind).length > 1) {
        var remove = el('button', 'ed-mini', '×');
        remove.type = 'button';
        remove.title = 'Удалить ' + s.label;
        remove.setAttribute('aria-label', remove.title);
        remove.addEventListener('click', function () {
          var live = activeTrend(s.key, curBound);
          if (!live) { renderPropsDialog(); return; }
          var removed = false;
          change(function () {
            removed = CL.removeTrendTag(model, live, s.key);
            if (removed && renameWidget) { sel = live.id; propsId = live.id; }
          }, null, { unplaced: renameWidget, tags: true, check: true });
          if (removed && renameWidget) select(live.id);
          renderPropsDialog();
        });
        row.appendChild(remove);
      }
      body.appendChild(field(s.label, row));
    });
    var add = el('button', 'ed-mini ed-trend-add', '+ Добавить тег');
    add.type = 'button';
    add.addEventListener('click', function () {
      var live = activeTrend();
      if (!live) { renderPropsDialog(); return; }
      var key;
      change(function () { key = CL.addTrendTag(model, live); }, null, { tags: true, check: true });
      renderPropsDialog();
      var input = $('propsBody').querySelector('[data-tag-key="' + key + '"]');
      if (input) { input.focus(); input.select(); }
    });
    body.appendChild(add);
  }

  function renderPropsDialog() {
    var w = propsId && find(propsId);
    if (!w) return;
    var def = CL.widgets[w.type];
    CL.widgetHelp.show($('propsDlg'), def);
    $('propsTitle').textContent = def ? def.title : w.type;
    var singleIdTag = !!CL.singleIdTag;
    var schemaOwnsNumberType = singleIdTag && (w.type === 'setpoint' || w.type === 'select');
    $('propsDlg').classList.toggle('is-single-id', singleIdTag);
    $('propsClose').hidden = singleIdTag;
    var idIn = $('propsId');
    idIn.hidden = singleIdTag;
    idIn.value = w.id;
    idIn.onchange = function () {
      var v = idIn.value.trim();
      if (!v || (v !== w.id && find(v))) { idIn.value = w.id; toast('id пустой или уже занят'); return; }
      change(function () { w.id = v; sel = v; propsId = v; }, null, { unplaced: true, check: true });
      select(v);
    };

    var body = $('propsBody');
    body.textContent = '';
    if (!def) { body.appendChild(el('div', 'ed-chk', 'Неизвестный тип виджета')); return; }

    if (def.dynamicTags) {
      renderTrendTags(body, w, singleIdTag);
    } else if (def.tags.length) {
      body.appendChild(el('div', 'ed-sec', 'Сигнал / Пин блока'));
      def.tags.forEach(function (s) {
        var curBound = w.bind[s.key] || '';
        var tagObj = curBound ? findTag(curBound) : null;
        var nameIn = el('input');
        nameIn.type = 'text';
        nameIn.value = curBound;
        nameIn.placeholder = s.optional ? 'Не задан' : 'Имя пина';
        nameIn.addEventListener('change', function () {
          var nextName = nameIn.value.trim();
          if (!nextName) {
            if (!s.optional || singleIdTag) {
              nameIn.value = w.bind[s.key] || '';
              toast('Имя пина не может быть пустым');
              return;
            }
            change(function () { delete w.bind[s.key]; pruneUnusedTags(); }, null, { tags: true, check: true });
            renderPropsDialog();
            return;
          }
          var existing = findTag(nextName);
          if ((existing && nextName !== w.bind[s.key]) || (singleIdTag && nextName !== w.id && find(nextName))) {
            nameIn.value = w.bind[s.key] || '';
            toast('Пин «' + nextName + '» уже занят');
            return;
          }
          change(function () {
            if (singleIdTag) {
              w.id = nextName; sel = nextName; propsId = nextName;
            }
            var prev = w.bind[s.key] || '';
            var t = prev ? findTag(prev) : null;
            if (t) {
              t.name = nextName;
              renameTag(prev, nextName);
            } else {
              model.tags.push({
                name: nextName,
                type: s.types[0] || 'number',
                writable: !!s.writable,
                outputOnly: false,
                page: w.page
              });
              w.bind[s.key] = nextName;
            }
          }, null, { unplaced: singleIdTag, tags: true, check: true });
          if (singleIdTag) select(nextName);
          renderPropsDialog();
        });
        body.appendChild(field(s.label, nameIn));

        if (tagObj && s.types.length > 1) {
          var typeSel = el('select');
          var typeLabels = { number: 'Число', bool: 'Логический (bool)', string: 'Строка' };
          s.types.forEach(function (tp) {
            var o = el('option', '', typeLabels[tp] || tp);
            o.value = tp;
            typeSel.appendChild(o);
          });
          typeSel.value = tagObj.type;
          typeSel.addEventListener('change', function () {
            change(function () {
              tagObj.type = typeSel.value;
              if (tagObj.type !== 'number') delete tagObj.cType;
            }, null, { tags: true, check: true });
            renderPropsDialog();
          });
          body.appendChild(field('Тип сигнала', typeSel));
        }

        if (!schemaOwnsNumberType && tagObj && tagObj.type === 'number') {
          var cTypeSel = el('select');
          [['float', 'Дробное (float)'], ['int', 'Целое (int)']].forEach(function (pair) {
            var o = el('option', '', pair[1]);
            o.value = pair[0];
            cTypeSel.appendChild(o);
          });
          cTypeSel.value = tagObj.cType === 'int' ? 'int' : 'float';
          cTypeSel.addEventListener('change', function () {
            change(function () { tagObj.cType = cTypeSel.value; }, null, { tags: true, check: true });
          });
          body.appendChild(field('Тип числа', cTypeSel));
        }

        if (tagObj && s.writable) {
          var outOnly = el('input');
          outOnly.type = 'checkbox';
          outOnly.checked = !!tagObj.outputOnly;
          outOnly.addEventListener('change', function () {
            change(function () {
              tagObj.outputOnly = outOnly.checked;
              if (outOnly.checked) tagObj.writable = true;
            }, null, { tags: true, check: true });
          });
          body.appendChild(field('Только выход', outOnly, true));
        }
      });
    }

    if (schemaOwnsNumberType) {
      // CrabLogic compiles the widget's real port from props.integer.
      // The generic dashboard tag's cType alone does not change it.
      var numberType = el('select');
      [['float', 'Дробное (float)'], ['int', 'Целое (int)']].forEach(function (pair) {
        var option = el('option', '', pair[1]);
        option.value = pair[0];
        numberType.appendChild(option);
      });
      numberType.value = w.props.integer === true ? 'int' : 'float';
      numberType.addEventListener('change', function () {
        change(function () {
          w.props.integer = numberType.value === 'int';
          var tag = w.bind.value === w.id ? findTag(w.id) : null;
          var shared = model.widgets.some(function (other) {
            return other !== w && Object.values(other.bind || {}).indexOf(w.id) !== -1;
          });
          if (tag && tag.type === 'number' && !shared) tag.cType = numberType.value;
        }, null, { tags: true, check: true });
      });
      body.appendChild(field('Тип числа', numberType));
    }

    if (def.props.length) {
      body.appendChild(el('div', 'ed-sec', 'Свойства'));
      def.props.forEach(function (p) {
        if (schemaOwnsNumberType && p.key === 'integer') return;
        var cur = w.props[p.key] !== undefined ? w.props[p.key] : p.default;
        var input;
        if (p.type === 'bool') {
          input = el('input'); input.type = 'checkbox'; input.checked = !!cur;
          input.addEventListener('change', function () { change(function () { w.props[p.key] = input.checked; }, 'p:' + w.id + p.key, {}); });
          body.appendChild(field(p.label, input, true));
          return;
        }
        if (p.type === 'select') {
          input = el('select');
          p.options.forEach(function (o) { var op = el('option', '', o.label); op.value = o.value; input.appendChild(op); });
          input.value = cur;
          input.addEventListener('change', function () { change(function () { w.props[p.key] = input.value; }, 'p:' + w.id + p.key, {}); });
        } else if (p.type === 'number') {
          input = numInput(cur, function (v) {
            change(function () { if (v === undefined) delete w.props[p.key]; else w.props[p.key] = v; }, 'p:' + w.id + p.key, {});
          }, { min: p.min == null ? '' : p.min, max: p.max == null ? '' : p.max, placeholder: p.default == null ? 'по умолчанию' : '' });
          if (p.step && p.step !== 'any') input.step = p.step;
        } else {
          input = el('input'); input.type = p.type === 'color' ? 'color' : 'text'; input.value = cur == null ? '' : cur;
          if (p.type === 'color') input.setAttribute('list', 'clColorPalette');
          input.addEventListener('input', function () { change(function () { w.props[p.key] = input.value; }, 'p:' + w.id + p.key, {}); });
        }
        body.appendChild(field(p.label, input));
      });
    }

    body.appendChild(el('div', 'ed-sec', 'Вид и расположение'));
    var cCtrl = colorControl(w.color || '', '#2b6cb0', function (v) { change(function () { w.color = v; }, 'c:' + w.id, {}); });
    var bCtrl = colorControl(w.back || '', '#ffffff', function (v) { change(function () { w.back = v; }, 'b:' + w.id, {}); });
    var clrRow = el('div', 'ed-grid2');
    clrRow.appendChild(field('Цвет', cCtrl)); clrRow.appendChild(field('Фон', bCtrl));
    body.appendChild(clrRow);

    var pgSel = el('select');
    model.pages.forEach(function (nm, pi) { var o = el('option', '', nm); o.value = String(pi); pgSel.appendChild(o); });
    pgSel.value = String(w.page);
    pgSel.addEventListener('change', function () {
      var np = parseInt(pgSel.value, 10) || 0;
      change(function () {
        w.page = np;
        w.card = Math.max(0, Math.min(cardsOn(np).length - 1, w.card | 0));
        curPage = np;
      }, null, { tabs: true, check: true });
      renderPropsDialog();
    });
    body.appendChild(field('Страница', pgSel));

    var lIn = numInput(w.layer, function (v) { change(function () { w.layer = isNum(v) ? (v | 0) : 0; }, 'l:' + w.id, {}); }, { step: 1 });
    lIn.style.width = '64px';
    var hide = el('input'); hide.type = 'checkbox'; hide.checked = !!(w.mobile && w.mobile.hide);
    hide.addEventListener('change', function () {
      change(function () { w.mobile = w.mobile || {}; if (hide.checked) w.mobile.hide = true; else delete w.mobile.hide; if (!Object.keys(w.mobile).length) delete w.mobile; }, null, {});
    });
    var lmRow = el('div', 'ed-grid2');
    lmRow.appendChild(field('Слой', lIn));
    lmRow.appendChild(field('Скрыть на телефоне', hide, true));
    body.appendChild(lmRow);

    $('propsUnplace').style.display = w.placed === false ? 'none' : '';
  }

  $('propsClose').addEventListener('click', function () { $('propsDlg').close(); });
  $('propsDone').addEventListener('click', function () { $('propsDlg').close(); });
  $('propsUnplace').addEventListener('click', function () {
    var w = propsId && find(propsId);
    if (!w) return;
    $('propsDlg').close();
    change(function () { w.placed = false; });
    select(null);
  });
  $('propsDup').addEventListener('click', function () {
    if (!propsId) return;
    sel = propsId;
    duplicateSel();
    $('propsDlg').close();
  });
  $('propsDel').addEventListener('click', function () {
    if (!propsId) return;
    sel = propsId;
    $('propsDlg').close();
    deleteSel();
  });

  function duplicateSel() {
    var w = sel && find(sel);
    if (!w) return;
    var c = CL.util.clone(w); c.id = uid(w.type); c.placed = true; c.page = curPage;
    var pl = resolvePlacement(w.w, w.h, curPage, null, null, w.card, w.layer | 0);
    c.card = pl.card; c.x = pl.x; c.y = pl.y;
    change(function () {
      if (pl.addCard) model.pageCards[curPage].push('Карточка ' + (model.pageCards[curPage].length + 1));
      model.widgets.push(c);
    });
    if (pl.addCard) toast('Добавлена новая карточка');
    panel.setCard(pl.card, true);
    select(c.id);
  }
  function deleteSel() {
    if (!sel) return;
    var id = sel;
    change(function () {
      model.widgets = model.widgets.filter(function (w) { return w.id !== id; });
      pruneUnusedTags();
    }, null, { tags: true });
    select(null);
  }

  // ---------- stage: select / drag / resize / drop / dblclick ----------
  function decorate() {
    var oldAdd = panel.deck.querySelector('.ed-add-slide');
    if (oldAdd) oldAdd.remove();
    (panel.grids || []).forEach(function (g) {
      Array.prototype.forEach.call(g.children, function (it) {
        if (!it.classList.contains('cl-item')) return;
        it.classList.toggle('ed-sel', it.dataset.id === sel);
        if (edit) {
          var oldCap = it.querySelector('.ed-cap'), oldH = it.querySelector('.ed-handle');
          if (oldCap) oldCap.remove();
          if (oldH) oldH.remove();
          var w = find(it.dataset.id);
          var cap = el('div', 'ed-cap', (w && w.props && w.props.label) || it.dataset.id);
          it.appendChild(cap);
          it.appendChild(el('div', 'ed-handle'));
        }
      });
    });
    if (edit && curPage >= 0) {
      var cards = cardsOn(curPage);
      (panel._cardEls || []).forEach(function (cardEl, ci) {
        var tools = cardEl.querySelector('.cl-card-tools');
        var titleEl = cardEl.querySelector('.cl-card-title');
        if (titleEl) titleEl.ondblclick = function (e) { e.stopPropagation(); startRenameCard(titleEl, ci); };
        if (!tools) return;
        tools.textContent = '';
        function cbtn(lbl, title, cls, disabled, fn) {
          var b = el('button', 'ed-cbtn' + (cls ? ' ' + cls : ''), lbl);
          b.type = 'button'; b.title = title; b.disabled = !!disabled;
          b.addEventListener('click', function (e) { e.stopPropagation(); fn(); });
          tools.appendChild(b);
        }
        cbtn('\u270E', 'Переименовать карточку', '', false, function () { if (titleEl) startRenameCard(titleEl, ci); });
        cbtn('\u2190', 'Сдвинуть влево', '', ci === 0, function () { moveCard(ci, ci - 1); });
        cbtn('\u2192', 'Сдвинуть вправо', '', ci === cards.length - 1, function () { moveCard(ci, ci + 1); });
        cbtn('\u2715', 'Удалить карточку', 'del', cards.length <= 1, function () { deleteCard(ci); });
      });
      var slide = el('div', 'cl-slide ed-add-slide');
      var addB = el('button', 'ed-card-add', '+ Карточка');
      addB.type = 'button'; addB.title = 'Добавить карточку на страницу';
      addB.addEventListener('click', addCard);
      slide.appendChild(addB);
      panel.deck.appendChild(slide);
    }
  }
  function metricsForGrid(g) {
    var r = g.getBoundingClientRect();
    return { rect: r, sx: r.width / gridCols(), sy: r.height / gridRows() };
  }
  function gridAt(clientX, clientY) {
    var gs = panel.grids || [], best = null, bestD = Infinity;
    for (var i = 0; i < gs.length; i++) {
      var g = gs[i], r = g.getBoundingClientRect();
      if (!r.width || !r.height) continue;
      if (clientX >= r.left && clientX <= r.right && clientY >= r.top && clientY <= r.bottom) {
        return { grid: g, card: g.dataset.card | 0, rect: r };
      }
      var dx = Math.max(r.left - clientX, 0, clientX - r.right);
      var dy = Math.max(r.top - clientY, 0, clientY - r.bottom);
      var d = dx * dx + dy * dy;
      if (d < bestD) { bestD = d; best = { grid: g, card: g.dataset.card | 0, rect: r }; }
    }
    return best;
  }
  function cellAt(clientX, clientY) {
    var hit = gridAt(clientX, clientY);
    if (!hit) return null;
    var m = metricsForGrid(hit.grid);
    var x = Math.floor((clientX - m.rect.left) / m.sx);
    var y = Math.floor((clientY - m.rect.top) / m.sy);
    return {
      card: hit.card,
      x: Math.max(0, Math.min(gridCols() - 1, x)),
      y: Math.max(0, Math.min(gridRows() - 1, y))
    };
  }
  function placeCss(item, p) {
    var s = item.style;
    s.setProperty('--x', p.x); s.setProperty('--y', p.y); s.setProperty('--w', p.w); s.setProperty('--h', p.h);
  }
  function clearDropHighlight() {
    Array.prototype.forEach.call(panel.deck.querySelectorAll('.cl-card.drop-over'), function (c) { c.classList.remove('drop-over'); });
  }

  $('stage').addEventListener('dblclick', function (e) {
    if (!edit) return;
    var item = e.target.closest('.cl-item');
    if (item) openProps(item.dataset.id);
  });

  $('stage').addEventListener('contextmenu', function (e) {
    if (!edit || curPage < 0) return;
    if (e.target.closest('.cl-card-tools, .ed-card-add, .ed-card-ren, .cl-menu, .cl-menulist, .cl-dots')) return;
    if (!e.target.closest('.cl-card')) return;
    e.preventDefault();
    var item = e.target.closest('.cl-item');
    openStageMenu(e.clientX, e.clientY, item ? item.dataset.id : null);
  });

  $('stage').addEventListener('pointerdown', function (e) {
    if (!edit || e.button > 0) return;
    if (e.target.closest('.cl-card-tools, .ed-card-add, .ed-card-ren, .cl-menu, .cl-menulist, .cl-dots')) return;
    var item = e.target.closest('.cl-item');
    if (!item) { select(null); return; }
    var w = find(item.dataset.id);
    if (!w) return;
    if (sel !== w.id) select(w.id);
    var def = CL.widgets[w.type], ms = (def && def.minSize) || { w: 1, h: 1 };
    var resizing = e.target.classList.contains('ed-handle');
    var origCard = w.card | 0, curCard = origCard;
    var origGrid = item.parentElement, curGrid = origGrid;
    var m = metricsForGrid(origGrid);
    var o = { x: w.x, y: w.y, w: w.w, h: w.h }, cur = { x: w.x, y: w.y, w: w.w, h: w.h };
    var x0 = e.clientX, y0 = e.clientY, moved = false, captured = false, pid = e.pointerId;
    var grabX = x0 - (m.rect.left + o.x * m.sx), grabY = y0 - (m.rect.top + o.y * m.sy);
    var cols = gridCols(), rows = gridRows();

    function mv(ev) {
      if (!captured && (Math.abs(ev.clientX - x0) > 3 || Math.abs(ev.clientY - y0) > 3)) {
        captured = true;
        try { $('stage').setPointerCapture(pid); } catch (ex) { /* ignore */ }
        item.classList.add('ed-drag');
      }
      if (!captured) return;
      var free = !!ev.shiftKey;
      if (resizing) {
        var tw = snapVal(Math.max(ms.w, Math.min(cols - o.x, o.w + (ev.clientX - x0) / m.sx)), free);
        var th = snapVal(Math.max(ms.h, Math.min(rows - o.y, o.h + (ev.clientY - y0) / m.sy)), free);
        var lim = maxResize(o.x, o.y, o.w, o.h, tw, th, curPage, origCard, w.id, w.layer | 0, cols, rows);
        cur.w = snapVal(lim.w, free);
        cur.h = snapVal(lim.h, free);
      } else {
        var hit = gridAt(ev.clientX, ev.clientY);
        if (hit) {
          var hm = metricsForGrid(hit.grid);
          if (hit.card !== curCard) {
            curCard = hit.card;
            curGrid = hit.grid;
            curGrid.appendChild(item);
            clearDropHighlight();
            var ce = curGrid.closest('.cl-card');
            if (ce && curCard !== origCard) ce.classList.add('drop-over');
          }
          cur.x = snapVal(Math.max(0, Math.min(cols - o.w, (ev.clientX - grabX - hm.rect.left) / hm.sx)), free);
          cur.y = snapVal(Math.max(0, Math.min(rows - o.h, (ev.clientY - grabY - hm.rect.top) / hm.sy)), free);
        }
      }
      moved = curCard !== origCard || cur.x !== o.x || cur.y !== o.y || cur.w !== o.w || cur.h !== o.h;
      placeCss(item, cur);
    }
    function up(ev) {
      window.removeEventListener('pointermove', mv); window.removeEventListener('pointerup', up); window.removeEventListener('pointercancel', up);
      clearDropHighlight();
      item.classList.remove('ed-drag');
      if (!moved) return;
      var n = { card: curCard, x: cur.x, y: cur.y, w: cur.w, h: cur.h };
      if (resizing || (ev && ev.shiftKey && n.card === origCard)) {
        if (!isFree(n.x, n.y, n.w, n.h, curPage, n.card, w.id, w.layer | 0)) { n = { card: origCard, x: o.x, y: o.y, w: o.w, h: o.h }; toast('Место занято'); }
      } else if (!isFree(n.x, n.y, n.w, n.h, curPage, n.card, w.id, w.layer | 0)) {
        var alt = findFreeInCard(n.w, n.h, curPage, n.card, w.layer | 0);
        if (alt) { n.x = alt.x; n.y = alt.y; }
        else { n = { card: origCard, x: o.x, y: o.y, w: o.w, h: o.h }; toast('В карточке нет места'); }
      }
      change(function () { w.card = n.card; w.x = n.x; w.y = n.y; w.w = n.w; w.h = n.h; }, null, { check: true });
    }
    window.addEventListener('pointermove', mv); window.addEventListener('pointerup', up); window.addEventListener('pointercancel', up);
    e.preventDefault();
  });

  // HTML5 drag-and-drop onto stage (from palette, unplaced, or host)
  function dropFromText(text, cx, cy) {
    if (!text) return;
    var cell = isNum(cx) && isNum(cy) ? cellAt(cx, cy) : null;
    if (text.indexOf('type:') === 0) addWidget(text.slice(5), cell && cell.x, cell && cell.y, cell && cell.card);
    else if (text.indexOf('unplaced:') === 0) placeWidget(text.slice(9), cell && cell.x, cell && cell.y, cell && cell.card);
    else if (find(text)) placeWidget(text, cell && cell.x, cell && cell.y, cell && cell.card);
    else if (CL.widgets[CL.resolveType(text)]) addWidget(text, cell && cell.x, cell && cell.y, cell && cell.card);
  }
  $('area').addEventListener('dragover', function (e) {
    e.preventDefault();
    e.dataTransfer.dropEffect = 'copy';
    $('area').classList.add('drop-over');
    clearDropHighlight();
    var hit = gridAt(e.clientX, e.clientY);
    if (hit) { var c = hit.grid.closest('.cl-card'); if (c) c.classList.add('drop-over'); }
  });
  $('area').addEventListener('dragleave', function (e) {
    if (!$('area').contains(e.relatedTarget)) { $('area').classList.remove('drop-over'); clearDropHighlight(); }
  });
  $('area').addEventListener('drop', function (e) {
    e.preventDefault();
    $('area').classList.remove('drop-over');
    clearDropHighlight();
    dropFromText(e.dataTransfer.getData('text/plain'), e.clientX, e.clientY);
  });

  document.addEventListener('keydown', function (e) {
    if (e.key === 'Escape' && !$('tabMenu').hidden) { $('tabMenu').hidden = true; return; }
    if ($('propsDlg').open || $('connDlg').open || $('tagDlg').open) return;
    var t = e.target.tagName;
    if (t === 'INPUT' || t === 'SELECT' || t === 'TEXTAREA') return;
    var k = e.key, ctrl = e.ctrlKey || e.metaKey;
    if (ctrl && (e.code === 'KeyZ' || k.toLowerCase() === 'z')) {
      if (isEmbed) postToParent({ cl: 'key', code: 'KeyZ', shift: e.shiftKey });
      e.preventDefault(); e.shiftKey ? redo() : undo(); return;
    }
    if (ctrl && (e.code === 'KeyY' || k.toLowerCase() === 'y')) {
      if (isEmbed) postToParent({ cl: 'key', code: 'KeyY', shift: false });
      e.preventDefault(); redo(); return;
    }
    if (!edit || !sel) return;
    if (k === 'Enter') { e.preventDefault(); openProps(sel); return; }
    if (ctrl && k.toLowerCase() === 'd') { e.preventDefault(); duplicateSel(); return; }
    if (k === 'Delete' || k === 'Backspace') { e.preventDefault(); deleteSel(); return; }
    var d = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[k];
    if (d) {
      e.preventDefault();
      var w = find(sel), free = !!e.shiftKey, step = free ? (1 / gridCell()) : 1;
      var nx = snapVal(Math.max(0, Math.min(gridCols() - w.w, w.x + d[0] * step)), free);
      var ny = snapVal(Math.max(0, Math.min(gridRows() - w.h, w.y + d[1] * step)), free);
      if (isFree(nx, ny, w.w, w.h, curPage, w.card | 0, w.id, w.layer | 0)) change(function () { w.x = nx; w.y = ny; }, 'arrow', { check: true });
    }
  });

  // ---------- view modes + toolbar ----------
  var userZoom = 1;
  function setZoom(z) {
    userZoom = Math.round(Math.max(0.5, Math.min(2, z)) * 10) / 10;
    $('zReset').textContent = Math.round(userZoom * 100) + '%';
    fit();
  }
  $('zIn').addEventListener('click', function () { setZoom(userZoom + 0.1); });
  $('zOut').addEventListener('click', function () { setZoom(userZoom - 0.1); });
  $('zReset').addEventListener('click', function () { setZoom(1); });

  // Средняя кнопка мыши: перетягивание поля. Перехватываем до виджетов и отключаем автопрокрутку Windows.
  var area = $('area'), panFrom = null;
  area.addEventListener('mousedown', function (e) { if (e.button === 1) e.preventDefault(); });
  area.addEventListener('pointerdown', function (e) {
    if (e.button !== 1) return;
    e.preventDefault(); e.stopPropagation();
    panFrom = { x: e.clientX, y: e.clientY, sl: area.scrollLeft, st: area.scrollTop };
    area.setPointerCapture(e.pointerId);
    area.classList.add('panning');
  }, true);
  area.addEventListener('pointermove', function (e) {
    if (!panFrom) return;
    area.scrollLeft = panFrom.sl - (e.clientX - panFrom.x);
    area.scrollTop = panFrom.st - (e.clientY - panFrom.y);
  });
  function endPan() { panFrom = null; area.classList.remove('panning'); }
  area.addEventListener('pointerup', endPan);
  area.addEventListener('pointercancel', endPan);
  area.addEventListener('auxclick', function (e) { if (e.button === 1) e.preventDefault(); });
  // Ctrl + колесо (и щипок на тачпаде): масштаб, без прокрутки страницы
  area.addEventListener('wheel', function (e) {
    if (!e.ctrlKey) return;
    e.preventDefault();
    setZoom(userZoom + (e.deltaY < 0 ? 0.1 : -0.1));
  }, { passive: false });

  function fit() {
    var frame = $('frame'), avail = Math.max(200, $('area').clientWidth - 26);
    var previewMode = !edit || widthMode !== 'desktop';
    var isLand = widthMode === 'phone-land';
    var isTabLand = widthMode === 'tablet-land';
    frame.classList.toggle('dev', previewMode);
    frame.classList.toggle('phone-land', isLand);
    frame.classList.toggle('tablet-land', isTabLand);
    panel.host.classList.toggle('cl-phone-land', isLand);
    panel.host.classList.toggle('cl-tablet-land', isTabLand);
    var w = WIDTHS[widthMode];
    if (widthMode === 'desktop' && avail >= w) {
      frame.style.width = '100%';
      frame.style.zoom = userZoom;
    } else {
      frame.style.width = w + 'px';
      frame.style.zoom = Math.min(1, avail / w) * userZoom;
    }
    panel._fitScale();
  }
  function setView(v) {
    if (!v) return;
    if (typeof v.edit === 'boolean') edit = !isView && v.edit;
    if (v.width !== undefined) widthMode = WIDTH_MAP[String(v.width)] || 'desktop';
    if (typeof v.theme === 'string') { model.theme = v.theme === 'dark' ? 'dark' : 'light'; save(); }
    if (isNum(v.page)) curPage = Math.max(-1, Math.min(model.pages.length - 1, v.page | 0));
    panel.host.classList.toggle('cl-phone-land', widthMode === 'phone-land');
    panel.host.classList.toggle('cl-tablet-land', widthMode === 'tablet-land');
    panel.setEdit(edit);
    panel.page = curPage;
    if ($('chkEdit')) $('chkEdit').checked = edit;
    Array.prototype.forEach.call($('modes').children, function (b) { b.classList.toggle('on', b.dataset.mode === widthMode); });
    panel.setModel(model);
    decorate();
    renderTabs();
    if (simPorts) pushSim();
    fit();
    postViewState();
  }
  if ($('chkEdit')) $('chkEdit').addEventListener('change', function () { setView({ edit: $('chkEdit').checked }); });

  // Collapsible side panels
  var hideLeft = false, hideRight = false;
  if (!noStorage) {
    try {
      hideLeft = localStorage.getItem(LS_HIDE_LEFT) === '1';
      hideRight = localStorage.getItem(LS_HIDE_RIGHT) === '1';
    } catch (e) { /* ignore */ }
  }
  function syncSidePanels() {
    document.body.classList.toggle('hide-left', hideLeft);
    document.body.classList.toggle('hide-right', hideRight);
    if ($('bToggleLeft')) {
      $('bToggleLeft').classList.toggle('on', !hideLeft);
      $('bToggleLeft').title = hideLeft ? 'Показать панель «Проект»' : 'Скрыть панель «Проект»';
    }
    if ($('bToggleRight')) {
      $('bToggleRight').classList.toggle('on', !hideRight);
      $('bToggleRight').title = hideRight ? 'Показать панель «Виджеты»' : 'Скрыть панель «Виджеты»';
    }
    fit();
  }
  if ($('bToggleLeft')) {
    $('bToggleLeft').addEventListener('click', function () {
      hideLeft = !hideLeft;
      if (!noStorage) { try { localStorage.setItem(LS_HIDE_LEFT, hideLeft ? '1' : '0'); } catch (e) {} }
      syncSidePanels();
    });
  }
  if ($('bToggleRight')) {
    $('bToggleRight').addEventListener('click', function () {
      hideRight = !hideRight;
      if (!noStorage) { try { localStorage.setItem(LS_HIDE_RIGHT, hideRight ? '1' : '0'); } catch (e) {} }
      syncSidePanels();
    });
  }
  syncSidePanels();
  $('modes').addEventListener('click', function (e) {
    var btn = e.target.closest('button[data-mode]');
    if (btn) setView({ width: btn.dataset.mode });
  });
  if (typeof ResizeObserver !== 'undefined') new ResizeObserver(fit).observe($('area'));
  window.addEventListener('resize', fit);

  $('bUndo').addEventListener('click', undo);
  $('bRedo').addEventListener('click', redo);
  $('bTheme').addEventListener('click', function () {
    change(function () { model.theme = model.theme === 'dark' ? 'light' : 'dark'; }, null, {});
    postViewState();
  });
  $('bPreview').addEventListener('click', function () { window.open('view.html', '_blank'); });
  $('bNew').addEventListener('click', function () {
    if (!confirm('Создать пустую панель? Несохранённое можно вернуть кнопкой «Отменить».')) return;
    change(function () { model = CL.migrate({ title: 'Панель управления', pages: ['Главная'], pageCards: [['Карточка 1']], tags: [], widgets: [] }); curPage = 0; });
    select(null);
  });
  $('bOpen').addEventListener('click', function () { $('fileIn').click(); });
  $('fileIn').addEventListener('change', function () {
    var f = $('fileIn').files[0];
    $('fileIn').value = '';
    if (!f) return;
    var r = new FileReader();
    r.onload = function () { try { loadModel(JSON.parse(r.result)); } catch (e) { toast('Не удалось прочитать JSON: ' + e.message); } };
    r.readAsText(f);
  });
  function loadModel(json, opts) {
    opts = opts || {};
    if (!json || !Array.isArray(json.tags) || !Array.isArray(json.widgets)) { toast('Это не файл панели (нужны tags и widgets)'); return false; }
    var m = CL.migrate(json);
    var silent = isView || !!opts.silent;
    var resetHistory = isView || !!opts.resetHistory;
    if (resetHistory) {
      undoStack = []; redoStack = []; lastKey = '';
      var preserveUi = !!opts.preserveUi;
      model = m;
      curPage = preserveUi ? Math.max(0, Math.min(curPage, m.pages.length - 1)) : 0;
      sel = (preserveUi && sel && find(sel)) ? sel : null;
      refresh({ tags: true, pageFields: true, tabs: true, unplaced: true, check: true, silent: silent });
      if ($('propsDlg').open) {
        if (preserveUi && propsId && find(propsId)) {
          if (!$('propsDlg').contains(document.activeElement)) renderPropsDialog();
        } else {
          $('propsDlg').close();
        }
      }
    } else {
      change(function () { model = m; curPage = 0; }, null, silent ? { tags: true, pageFields: true, tabs: true, unplaced: true, check: true, silent: true } : undefined);
      select(null);
    }
    if (!silent) {
      var errs = CL.validate(model);
      toast(m.__newer ? 'Файл новее редактора, часть свойств может не поддерживаться' : errs.length ? 'Открыто, замечаний: ' + errs.length : 'Панель открыта');
    }
    return true;
  }
  function downloadJson(name, obj) {
    var blob = new Blob([JSON.stringify(obj, null, 2)], { type: 'application/json' });
    var a = el('a'); a.href = URL.createObjectURL(blob); a.download = name;
    document.body.appendChild(a); a.click(); a.remove();
    setTimeout(function () { URL.revokeObjectURL(a.href); }, 1000);
  }
  $('bSave').addEventListener('click', function () {
    downloadJson((model.title || 'panel').replace(/[^\w\u0400-\u04FF.-]+/g, '_') + '.json', exportModel());
  });
  $('bCopyJson').addEventListener('click', function () {
    var txt = JSON.stringify(exportModel(), null, 2);
    if (navigator.clipboard) navigator.clipboard.writeText(txt).then(function () { toast('JSON скопирован'); }, function () { toast('Не удалось скопировать'); });
  });
  $('bExportMan').addEventListener('click', function () {
    downloadJson('dashboard.manifest.json', currentSchema());
  });

  // ---------- connection + crab-sim ----------
  var conn = { type: qp.get('adapter') || (isView ? 'none' : 'sim'), base: '', url: 'ws://127.0.0.1:8080/ws', interval: 1000, origin: '' };
  if (!qp.get('adapter') && !isView) {
    try { Object.assign(conn, JSON.parse(localStorage.getItem(LS_CONN) || '{}')); } catch (e) { /* ignore */ }
  }
  conn.token = sessionStorage.getItem('cl.token') || '';
  var adapter = null, unbind = null;
  var LABEL = { sim: 'Симуляция', http: 'HTTP', ws: 'WebSocket', post: 'postMessage', none: 'Нет данных' };

  function setStatus(s) {
    $('connDot').className = 'ed-dot ' + s.state;
    $('connTxt').textContent = conn.type === 'sim' && s.state === 'connected' ? 'Симуляция: вкл' : 'Включить симуляцию';
    $('bConn').title = conn.type === 'sim' ? 'Нажмите, чтобы выключить симуляцию' : 'Нажмите, чтобы включить симуляцию';
  }
  function disconnect() {
    if (unbind) unbind(); unbind = null;
    if (adapter) adapter.disconnect(true); adapter = null;
  }
  function connect() {
    disconnect();
    if (conn.type === 'none') { panel.setDisconnected(); setStatus({ state: 'disconnected' }); return; }
    var A = CL.adapters[conn.type] || CL.adapters.sim;
    adapter = new A({
      getTags: function () { return model.tags; },
      base: conn.base, url: conn.url, interval: conn.interval, origin: conn.origin,
      token: function () { return conn.token; }
    });
    unbind = CL.bind(panel, adapter, { onStatus: setStatus, onError: toast });
    adapter.connect();
  }
  function pushSim() {
    if (!simPorts) return;
    var batch = {};
    Object.keys(simPorts).forEach(function (k) {
      var p = simPorts[k];
      if (p && 'value' in p) batch[k] = p.value;
    });
    model.widgets.forEach(function (w) {
      var port = w.type === 'button' || w.type === 'switch' || w.type === 'slider' || w.type === 'setpoint' || w.type === 'text_input' || w.type === 'select' ? w.id + '.out' : w.id + (w.type === 'trend' && w.props.integer === true ? '.in_i' : '.in');
      if (w.bind.value && simPorts[port] && 'value' in simPorts[port]) batch[w.bind.value] = simPorts[port].value;
    });
    panel.update(batch);
  }

  var HINTS = {
    sim: 'Тестовые значения для проверки вида. Записи (кнопки, уставки, ползунки) применяются локально.',
    http: 'Мост: node server.js. Другая программа шлёт значения POST /api/values и забирает команды GET /api/writes. Пароль записи нужен для команд.',
    ws: 'Принимает JSON {"type":"values","values":[{"tag","value","quality"}]}; команды уходят как {"type":"write","tag","value","token"}.',
    post: 'Для встраивания: хост шлёт {cl:"values",values:[…]}, панель отвечает {cl:"write",tag,value}.',
    none: 'Данные не поступают: все виджеты показывают «нет связи».'
  };
  function syncDialog() {
    var t = $('cType').value;
    Array.prototype.forEach.call(document.querySelectorAll('#connForm [data-for]'), function (n) {
      n.style.display = n.dataset.for.split(' ').indexOf(t) >= 0 ? '' : 'none';
    });
    $('cHint').textContent = HINTS[t];
  }
  $('bConn').addEventListener('click', function () {
    conn.type = conn.type === 'sim' ? 'none' : 'sim';
    var keep = Object.assign({}, conn); delete keep.token;
    localStorage.setItem(LS_CONN, JSON.stringify(keep));
    connect();
  });
  $('cType').addEventListener('change', syncDialog);
  function readDialog() {
    conn.type = $('cType').value; conn.base = $('cBase').value.trim(); conn.url = $('cUrl').value.trim();
    conn.interval = Math.max(100, parseInt($('cInt').value, 10) || 1000); conn.origin = $('cOrigin').value.trim();
    conn.token = $('cTok').value;
    var keep = Object.assign({}, conn); delete keep.token;
    localStorage.setItem(LS_CONN, JSON.stringify(keep));
    sessionStorage.setItem('cl.token', conn.token);
  }
  $('cApply').addEventListener('click', function () { readDialog(); connect(); $('connDlg').close(); });
  $('cDisc').addEventListener('click', function () { readDialog(); conn.type = 'none'; connect(); $('connDlg').close(); });
  $('cClose').addEventListener('click', function () { $('connDlg').close(); });
  $('cPull').addEventListener('click', function () {
    readDialog();
    fetch(conn.base.replace(/\/+$/, '') + '/api/panel', { cache: 'no-store' })
      .then(function (r) { if (!r.ok) throw new Error('HTTP ' + r.status); return r.json(); })
      .then(function (j) { if (loadModel(j)) $('connDlg').close(); })
      .catch(function (e) { toast('Не загрузилось: ' + e.message); });
  });
  $('cPush').addEventListener('click', function () {
    readDialog();
    fetch(conn.base.replace(/\/+$/, '') + '/api/panel', {
      method: 'POST', headers: { 'Content-Type': 'application/json', 'x-write-token': conn.token }, body: JSON.stringify(exportModel())
    }).then(function (r) { if (!r.ok) throw new Error('HTTP ' + r.status); toast('Панель отправлена на мост'); })
      .catch(function (e) { toast('Не отправилось: ' + e.message); });
  });

  // ---------- host embedding API (cl v1 + CrabLogic crab-* compatibility) ----------
  panel.onWrite(function (d) {
    var r = CL.guardWrite(model, d.tag, d.value);
    if (!r.ok) {
      if (!adapter) toast(r.error);
      return;
    }
    postToParent({ cl: 'write', tag: d.tag, value: r.value, widget: d.widget });
    if (simPorts) {
      var port = simPorts[d.widget + '.out'] ? (d.widget + '.out') : d.tag;
      postToParent({ type: 'crab-sim-set', port: port, value: r.value });
    }
  });
  function applySystemTagOnModel(propKey, tagType, rawName) {
    var name = String(rawName || '').trim();
    if (!name) {
      model[propKey] = '';
      pruneUnusedTags();
      return;
    }
    if (!findTag(name)) {
      model.tags.push({ name: name, type: tagType, writable: false });
    }
    model[propKey] = name;
    pruneUnusedTags();
  }

  function setPageProps(patch) {
    if (!patch || typeof patch !== 'object') return;
    change(function () {
      if (typeof patch.enabled === 'boolean') model.enabled = patch.enabled;
      if (typeof patch.title === 'string') model.title = patch.title || 'Панель управления';
      if (Array.isArray(patch.pages) && patch.pages.length) model.pages = patch.pages.map(String);
      else if (typeof patch.pages === 'string') {
        var arr = patch.pages.split(';').map(function (s) { return s.trim(); }).filter(Boolean);
        if (arr.length) model.pages = arr;
      }
      if (typeof patch.password === 'string') model.password = patch.password;
      if (typeof patch.system === 'boolean') model.system = patch.system;
      if (typeof patch.bg === 'string') model.bg = patch.bg;
      if (typeof patch.cardBg === 'string') model.cardBg = patch.cardBg;
      if (typeof patch.cardInherit === 'boolean') {
        model.cardBg = patch.cardInherit ? 'inherit' : (model.cardBg === 'inherit' ? '' : model.cardBg);
      }
      if (typeof patch.tiles === 'boolean') model.tiles = patch.tiles;
      if (patch.theme === 'dark' || patch.theme === 'light') model.theme = patch.theme;
      if (typeof patch.soundTag === 'string') applySystemTagOnModel('soundTag', 'bool', patch.soundTag);
      if (typeof patch.notifyTag === 'string') applySystemTagOnModel('notifyTag', 'string', patch.notifyTag);
      var pr = isNum(patch.rows) ? patch.rows : (patch.grid && isNum(patch.grid.rows) ? patch.grid.rows : null);
      if (pr !== null) {
        model.grid = model.grid || { cols: CL.COLS, rows: CL.ROWS, cell: CL.CELL };
        model.grid.rows = Math.max(16, Math.min(48, pr | 0));
      }
      if (Array.isArray(hostCfg.customPageProps)) {
        hostCfg.customPageProps.forEach(function (cp) {
          if (cp && typeof cp.key === 'string' && cp.key in patch) {
            model[cp.key] = patch[cp.key];
          }
        });
      }
      model.pageCards = model.pages.map(function (_, pi) {
        return Array.isArray(model.pageCards[pi]) && model.pageCards[pi].length ? model.pageCards[pi] : ['Карточка 1'];
      });
      model.widgets.forEach(function (w) {
        if (w.page >= model.pages.length) w.page = model.pages.length - 1;
        var mc = model.pageCards[w.page].length - 1;
        if ((w.card | 0) > mc) w.card = mc;
      });
      if (curPage >= model.pages.length) curPage = model.pages.length - 1;
    }, 'props', { tags: true, pageFields: true, tabs: true, check: true });
    if (patch.theme === 'dark' || patch.theme === 'light') postViewState();
  }

  var HOST_THEME_MAP = {
    bg: '--e-bg',
    panel: '--e-panel',
    card: '--e-card',
    surface: '--e-surface',
    line: '--e-line',
    text: '--e-text',
    muted: '--e-muted',
    accent: '--e-accent',
    onAccent: '--e-on-accent',
    accentSoft: '--e-accent-soft',
    hover: '--e-hover',
    ok: '--e-ok',
    bad: '--e-bad',
    dangerBg: '--e-danger-bg',
    dangerBorder: '--e-danger-border',
    dangerText: '--e-danger-text',
    toastBg: '--e-toast-bg',
    toastText: '--e-toast-text',
    radius: '--e-r'
  };
  function setHostTheme(theme) {
    if (!theme || typeof theme !== 'object') return;
    var root = document.documentElement;
    if (theme.mode === 'dark' || theme.mode === 'light') {
      root.dataset.hostTheme = theme.mode;
      root.style.colorScheme = theme.mode;
      document.body.classList.toggle('ed-dark', theme.mode === 'dark');
    }
    if (theme.vars && typeof theme.vars === 'object') {
      Object.keys(theme.vars).forEach(function (k) {
        var val = theme.vars[k];
        if (typeof val !== 'string' || !val) return;
        var cssVar = HOST_THEME_MAP[k] || (k.indexOf('--e-') === 0 ? k : null);
        if (cssVar) root.style.setProperty(cssVar, val);
      });
    }
    if (theme.syncPanel === true && (theme.mode === 'dark' || theme.mode === 'light')) {
      setView({ theme: theme.mode });
    }
  }

  window.addEventListener('message', function (e) {
    if (e.source !== window.parent || !e.data) return;
    var d = e.data;
    // 1. Universal cl v1/v2 protocol
    if (d.cl === 'load') loadModel(d.panel, { resetHistory: !!d.resetHistory, silent: !!d.silent });
    else if (d.cl === 'get') postToParent({ cl: 'panel', panel: exportModel() });
    else if (d.cl === 'configure') configureHost(d);
    else if (d.cl === 'getSchema') postSchema();
    else if (d.cl === 'hostTheme') setHostTheme(d);
    else if (d.cl === 'status') {
      disconnect();
      var st = { state: d.state || 'disconnected', message: d.message || '' };
      if (panel.setConnStatus) panel.setConnStatus(st);
      if (st.state !== 'connected') panel.setDisconnected();
      setStatus(st);
    } else if (d.cl === 'values') {
      disconnect();
      if (panel.setConnStatus) panel.setConnStatus({ state: 'connected', message: '' });
      panel.update(d.values);
    }
    else if (d.cl === 'view') setView(d);
    else if (d.cl === 'add') addWidget(d.type, d.x, d.y);
    else if (d.cl === 'drop') dropFromText(d.id ? ('unplaced:' + d.id) : ('type:' + d.type), d.x, d.y);
    else if (d.cl === 'select') {
      var w = find(d.id);
      if (w) { if (w.page !== curPage) goPage(w.page); select(w.id); if (d.openProps) openProps(w.id); }
    } else if (d.cl === 'setPageProps') setPageProps(d.patch);
    // 2. CrabLogic WebFrame / designerLink compatibility
    else if (d.type === 'crab-designer') {
      if (typeof d.edit === 'boolean' || d.width !== undefined || typeof d.theme === 'string') {
        setView({ edit: d.edit, width: d.width, theme: d.theme });
      }
      if (typeof d.add === 'string') addWidget(d.add);
      if (typeof d.place === 'string') placeWidget(d.place);
      if (d.drop && typeof d.drop.text === 'string') dropFromText(d.drop.text, d.drop.x, d.drop.y);
    } else if (d.type === 'crab-sim') {
      if (d.ports) { simPorts = d.ports; disconnect(); pushSim(); }
      else { simPorts = null; connect(); }
    }
  });

  CL.exposeApi({
    apiVersion: CL.API_VERSION,
    getPanel: exportModel,
    loadPanel: loadModel,
    getManifests: function () { return CL.getManifests(hostCfg); },
    getPageSchema: function () { return CL.getPageSchema(hostCfg); },
    getViewModes: CL.getViewModes,
    getSchema: currentSchema,
    configure: configureHost,
    update: function (v) { panel.update(v); },
    onWrite: function (fn) { return panel.onWrite(fn); },
    onChange: function (fn) { changeListeners.push(fn); },
    flushSave: flushSave,
    hasPendingSave: function () { return !!saveTimer; },
    setView: setView,
    setHostTheme: setHostTheme,
    setPageProps: setPageProps,
    addWidget: addWidget,
    openProps: openProps
  });

  // ---------- start ----------
  renderPalette();
  refresh({ tags: true, pageFields: true, tabs: true, unplaced: true, check: true });
  connect();
  fit();

  var showId = qp.get('show');
  if (showId && find(showId)) {
    var sw = find(showId);
    if (sw.placed !== false) goPage(sw.page);
    select(sw.id);
    if (!isView) openProps(sw.id);
  }

  var initialSchema = currentSchema();
  postToParent({
    cl: 'ready',
    apiVersion: CL.API_VERSION,
    formatVersion: CL.FORMAT_VERSION,
    manifests: initialSchema.widgets,
    pageProps: initialSchema.pageProps,
    viewModes: initialSchema.viewModes,
    schema: initialSchema,
    panel: exportModel(),
    view: { edit: edit, width: widthMode, page: curPage, theme: model.theme }
  });
  postToParent({
    type: 'crab-palette', title: 'Виджеты',
    items: sortedManifests().map(function (m) {
      return { key: m.type, name: m.title, icon: m.icon, description: m.description };
    })
  });
})();
