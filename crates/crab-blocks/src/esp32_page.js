/* ESP32 device page adapter for CrabDashbord runtime (CL.Panel). */
(function () {
  'use strict';
  var CL = window.CL;
  var root = document.getElementById('root');
  var K = '';
  try { K = localStorage.getItem('crabk') || ''; } catch (e) {}

  function F(u, signal) {
    return fetch(u + (u.indexOf('?') < 0 ? '?' : '&') + 'k=' + encodeURIComponent(K), {
      headers: { 'X-Crab': '1' }, signal: signal
    });
  }

  function showLogin(bad) {
    root.textContent = '';
    var box = document.createElement('div');
    box.style.cssText = 'max-width:320px;margin:60px auto;padding:16px;display:flex;flex-direction:column;gap:8px;font:14px system-ui,sans-serif';
    var h = document.createElement('h2');
    h.textContent = 'Вход';
    h.style.margin = '0 0 4px';
    var inp = document.createElement('input');
    inp.type = 'password';
    inp.placeholder = 'Пароль';
    inp.style.cssText = 'padding:8px;border:1px solid #8886;border-radius:6px';
    var btn = document.createElement('button');
    btn.textContent = 'Войти';
    btn.style.cssText = 'padding:8px 14px;border:0;border-radius:6px;background:#2b6cb0;color:#fff;cursor:pointer';
    btn.onclick = function () {
      K = inp.value;
      try { localStorage.setItem('crabk', K); } catch (e) {}
      location.reload();
    };
    inp.onkeydown = function (e) { if (e.key === 'Enter') btn.onclick(); };
    box.appendChild(h);
    box.appendChild(inp);
    box.appendChild(btn);
    if (bad) {
      var err = document.createElement('div');
      err.textContent = 'Неверный пароль';
      err.style.color = '#d13b3b';
      box.appendChild(err);
    }
    root.appendChild(box);
    inp.focus();
  }

  var WRITABLE = {
    button: true, switch: true, slider: true,
    setpoint: true, text_input: true, select: true
  };
  var BOOL_TYPES = { lamp: true, button: true, switch: true, icon: true };
  var STR_TYPES = { text: true, text_input: true, logger: true, net: true };

  function legacyToModel(d) {
    var pages = (d.p || 'Главная').split(';').map(function (s) { return s.trim(); }).filter(Boolean);
    if (!pages.length) pages = ['Главная'];
    var tags = [];
    var widgets = [];
    (d.i || []).forEach(function (it, idx) {
      var t = CL.resolveType(it.k || 'number');
      var id = it.id ? 'w:' + it.id : 'w' + idx;
      var props = CL.defaultProps(t);
      if (t === 'label') props.text = it.l || '';
      else if ('label' in props) props.label = it.l || '';
      if ('units' in props && it.u) props.units = it.u;
      if ('decimals' in props && typeof it.d === 'number') props.decimals = it.d;
      if ('min' in props && typeof it.a === 'number') props.min = it.a;
      if ('max' in props && typeof it.b === 'number') props.max = it.b;
      if ('step' in props && typeof it.s === 'number' && it.s > 0) props.step = it.s;
      var tagType = BOOL_TYPES[t] ? 'bool' : (STR_TYPES[t] ? 'string' : 'number');
      tags.push({ name: id, type: tagType, writable: !!WRITABLE[t] });
      widgets.push({
        id: id, type: t, i: idx,
        page: Math.max(0, Math.min(pages.length - 1, ((it.g | 0) || 1) - 1)),
        card: 0,
        placed: (it.r | 0) >= 1,
        x: Math.max(0, ((it.c | 0) || 1) - 1),
        y: Math.max(0, ((it.r | 0) || 1) - 1),
        w: Math.max(1, (it.w | 0) || 4),
        h: Math.max(1, (it.h | 0) || 2),
        color: it.o || '',
        back: it.q || '',
        bind: { value: id },
        props: props
      });
    });
    return CL.migrate({
      version: 1,
      title: d.t || 'Панель управления',
      pages: pages,
      bg: d.bg || '',
      tiles: !!d.tl,
      system: d.y !== 0,
      grid: { cols: 24, rows: 30, cell: 24 },
      tags: tags,
      widgets: widgets
    });
  }

  var modelVersion;
  function start(raw) {
    var stale = false;
    function checkModel(version) {
      if (!stale && modelVersion && version !== modelVersion) {
        stale = true;
        root.inert = true;
        stopEvents();
        location.reload();
      }
      return !stale;
    }
    var isDash = raw && raw.version >= 1 && Array.isArray(raw.widgets);
    var model = isDash ? CL.migrate(raw) : legacyToModel(raw || {});
    var rawWidgets = isDash ? (raw.widgets || []) : [];

    var idxByTag = {};
    var idxByWidget = {};
    var boolTags = {};
    var tagMap = Object.create(null), rawTagMap = Object.create(null);
    (model.tags || []).forEach(function (t) { tagMap[t.name] = t; });
    // The full dashboard's tag slots are assigned by the WASM generator.
    // CL.migrate is allowed to discard transport metadata, so keep raw indices.
    (isDash && Array.isArray(raw.tags) ? raw.tags : []).forEach(function (t) {
      if (t && typeof t.name === 'string') rawTagMap[t.name] = t;
    });
    function chartNames(w) {
      return Object.keys(w.bind || {}).filter(function (key) {
        return (key === 'value' || /^value([2-9]|[1-9][0-9]+)$/.test(key)) && w.bind[key];
      }).map(function (key) { return w.bind[key]; });
    }

    (model.widgets || []).forEach(function (w, wi) {
      var rawW = rawWidgets[wi];
      var idx = (rawW && typeof rawW.i === 'number') ? rawW.i : (typeof w.i === 'number' ? w.i : null);
      if (idx === null) return;
      idxByWidget[w.id] = idx;
      var tag = (w.bind && w.bind.value) || w.id;
      if (!w.bind) w.bind = {};
      if (!w.bind.value) w.bind.value = tag;
      if (!tagMap[tag]) {
        var tType = BOOL_TYPES[w.type] ? 'bool' : (STR_TYPES[w.type] ? 'string' : 'number');
        var tObj = { name: tag, type: tType, writable: !!WRITABLE[w.type] };
        model.tags.push(tObj);
        tagMap[tag] = tObj;
      }
      idxByTag[tag] = idx;
      if (tagMap[tag].type === 'bool') boolTags[tag] = true;
      if (w.type === 'trend') chartNames(w).forEach(function (name) {
        if (name === tag) return;
        var entry = rawTagMap[name];
        if (!entry || !tagMap[name] || !Number.isInteger(entry.i) || entry.i < 0 || entry.i >= 32) return;
        idxByTag[name] = entry.i;
        if (tagMap[name].type === 'bool') boolTags[name] = true;
      });
    });

    if (model.theme === 'dark') {
      document.body.style.background = model.bg || '#1c2024';
      document.body.style.color = '#e4e7e9';
    } else if (model.bg) {
      document.body.style.background = model.bg;
    }

    var panel = new CL.Panel(root, model, { showHeader: true, edit: false, writeHoldMs: 0 });
    // This page has a fixed model. Coalesce only rendering, never button writes,
    // state changes, trend samples or log lines.
    var widgetById = Object.create(null), historyTags = Object.create(null);
    (model.widgets || []).forEach(function (w) {
      widgetById[w.id] = w;
      if (w.type === 'trend') {
        chartNames(w).forEach(function (tag) { historyTags[tag] = true; });
      }
    });
    // Separate latest values from ordered source samples and log messages.
    var trendRows = Object.create(null), logRows = Object.create(null);
    var trendTags = Object.create(null), logTags = Object.create(null);
    var trendMask = 0, logMask = 0;
    (model.widgets || []).forEach(function (w) {
      var row = idxByWidget[w.id], tag = w.bind && w.bind.value;
      if (row == null || !tag || row < 0 || row >= 32) return;
      if (w.type === 'trend') chartNames(w).forEach(function (name) {
        var index = idxByTag[name];
        if (!Number.isInteger(index) || index < 0 || index >= 32) return;
        trendRows[index] = name; trendTags[name] = true; trendMask = (trendMask | (1 << index)) >>> 0;
      });
      if (w.type === 'logger') {
        logRows[row] = tag; logTags[tag] = true; logMask = (logMask | (1 << row)) >>> 0;
      }
    });
    panel.setEventStreams(trendTags, logTags);
    if (panel._record && panel._viewFor && panel._refresh && window.requestAnimationFrame) {
      var record = panel._record, dirty = new Set(), scheduled = false;
      panel._record = function (tag, ts, value, quality) {
        if (historyTags[tag]) record.call(panel, tag, ts, value, quality);
      };
      function renderWidget(id) {
        var inst = panel.instances[id], widget = widgetById[id];
        if (inst && widget) inst.update(panel._viewFor(widget));
      }
      panel._refresh = function (id) {
        var widget = widgetById[id];
        if (!widget || widget.type === 'logger' || widget.type === 'trend' || BOOL_TYPES[widget.type]) {
          renderWidget(id);
          return;
        }
        dirty.add(id);
        if (!scheduled) {
          scheduled = true;
          window.requestAnimationFrame(function () {
            scheduled = false;
            dirty.forEach(renderWidget);
            dirty.clear();
          });
        }
      };
    }
    var writes = Object.create(null), revisions = Object.create(null), revision = 0;
    if (panel.setConnStatus) panel.setConnStatus({ state: 'connected', message: '' });

    panel.onWrite(function (ev) {
      if (stale) return;
      var idx = ev.widget in idxByWidget ? idxByWidget[ev.widget] : idxByTag[ev.tag];
      if (typeof idx !== 'number') return;
      var val = typeof ev.value === 'boolean' ? (ev.value ? 1 : 0) : ev.value;
      try {
        if (String(val).indexOf('\0') >= 0 ||
            encodeURIComponent(String(val)).replace(/%../g, 'x').length > 128) throw Error();
      } catch (_) {
        window.alert('Некорректный текст. Допускается до 128 байт UTF-8 без нулевого символа.');
        refreshState();
        return;
      }
      revisions[idx] = ++revision;
      var entry = writes[idx];
      if (entry) {
        // Preserve button edges, but avoid replaying a backlog of slider positions.
        if (!boolTags[ev.tag]) entry.queue.length = 0;
        entry.queue.push(val);
        return;
      }
      writes[idx] = { queue: [] };
      sendWrite(idx, val);
    });

    function sendWrite(idx, val) {
      var entry = writes[idx];
      entry.value = val;
      entry.confirmed = false;
      var uri = '/ui/set?i=' + idx + '&v=' + encodeURIComponent(String(val)) + (modelVersion ? '&model=' + modelVersion : '');
      var controller = new AbortController();
      var timeout = setTimeout(function () { controller.abort(); }, 3000);
      function finish(reply) {
        clearTimeout(timeout);
        if (reply && (reply.status === 409 || reply.s === 409)) checkModel(null);
        if (stale) return;
        if (entry.queue.length) return sendWrite(idx, entry.queue.shift());
        delete writes[idx];
        revisions[idx] = ++revision;
        // A successful HTTP response alone does not prove the value was applied.
        if (!entry.confirmed) refreshState();
      }
      if (wsOpen) {
        // over the open socket; no answer within its timeout counts as a failed write
        wsCall(uri, function (_, reply) { finish(reply); });
        return;
      }
      F(uri, controller.signal)
        .then(finish, finish);
    }

    var stateTimer, stateController, stateBusy = false, stateAgain = false;
    var stream, streamLive = false, retryTimer;
    // WebSocket /ui/ws: values and writes over one socket; SSE and polling are the fallback.
    var ws = null, wsOpen = false, wsFailed = false, wsId = 1, wsWait = {};
    var wsMs = 20;
    function validInterval(n) { return Number.isInteger(n) && n >= 10 && n <= 1000; }
    try {
      var saved = Number(localStorage.getItem('crabWsMs'));
      if (validInterval(saved)) wsMs = saved;
    } catch (e) {}
    var override = Number(new URLSearchParams(window.location && window.location.search).get('wsMs'));
    if (validInterval(override)) wsMs = override;
    function wsCall(uri, done) {
      var id = wsId++;
      var timer = setTimeout(function () { delete wsWait[id]; done(false); }, 3000);
      wsWait[id] = function (m) { clearTimeout(timer); done(m.s === 200, m); };
      try { ws.send(id + ' ' + uri); }
      catch (e) { clearTimeout(timer); delete wsWait[id]; done(false); }
    }
    var tags = Object.keys(idxByTag), byIndex = Object.create(null);
    tags.forEach(function (tag) {
      var i = idxByTag[tag];
      (byIndex[i] || (byIndex[i] = [])).push(tag);
    });
    function scheduleState(delay) {
      clearTimeout(stateTimer);
      stateTimer = setTimeout(pollState, delay);
    }
    function refreshState() {
      if (stale || (!tags.length && !modelVersion) || document.hidden) return;
      if (stateBusy) stateAgain = true;
      else scheduleState(0);
    }
    function applyState(values, pollRevision) {
      if (!values || typeof values !== 'object') return;
      if (stale || (pollRevision === undefined && !checkModel(values._model))) return;
      var batch = {};
      Object.keys(values).forEach(function (key) {
        (byIndex[key] || []).forEach(updateTag);
      });
      function updateTag(tag) {
        var idx = idxByTag[tag];
        if (pollRevision !== undefined && revisions[idx] > pollRevision) return;
        if (Object.prototype.hasOwnProperty.call(values, idx)) {
          var v = values[idx];
          var entry = writes[idx];
          if (entry) {
            if (entry.queue.length) return;
            var matches = boolTags[tag] ? (v !== 0 && v !== false && v !== '0') === !!entry.value
              : String(v) === String(entry.value);
            if (!entry.confirmed && !matches) return;
            entry.confirmed = true;
          }
          if (pollRevision === undefined) revisions[idx] = ++revision;
          if (pollRevision !== undefined && !revisions[idx]) revisions[idx] = ++revision;
          batch[tag] = boolTags[tag] ? (v !== 0 && v !== false && v !== '0') : v;
        }
      }
      panel.update(batch);
    }
    function pollState() {
      if (stale || stateBusy) return;
      stateBusy = true;
      var started = performance.now();
      var pollRevision = revision;
      var failed = false;
      var controller = stateController = new AbortController();
      var timeout = setTimeout(function () { controller.abort(); }, 3000);
      F('/ui/state', controller.signal)
        .then(function (r) {
          if (!r.ok || !checkModel(r.headers && r.headers.get('X-Crab-Model'))) throw new Error('state request failed');
          return r.json();
        })
        .then(function (values) { applyState(values, pollRevision); })
        .catch(function () { failed = true; })
        .then(function () {
          clearTimeout(timeout);
          stateBusy = false;
          stateController = null;
          var immediate = stateAgain;
          stateAgain = false;
          if (streamLive && !immediate) return;
          // A fast link updates at 5 Hz; slow links, failed requests and hidden tabs yield.
          scheduleState(document.hidden ? 1500 : failed ? 1000 : immediate ? 0 :
            Math.max(75, 200 - (performance.now() - started)));
        });
    }
    function endSocket() {
      ws = null; wsOpen = false; streamLive = false;
      Object.keys(wsWait).forEach(function (id) {
        var f = wsWait[id]; delete wsWait[id]; f({ s: 0 });
      });
    }
    function startEvents() {
      if (stale || ws || stream || document.hidden) return;
      if (wsFailed || typeof WebSocket === 'undefined') return startSse();
      var s, gotMessage = false;
      try {
        s = new WebSocket((location.protocol === 'https:' ? 'wss://' : 'ws://') + location.host +
          '/ui/ws?k=' + encodeURIComponent(K) + '&wsMs=' + wsMs);
      } catch (e) { wsFailed = true; return startSse(); }
      ws = s;
      s.onopen = function () { if (ws === s) wsOpen = true; };
      s.onmessage = function (e) {
        if (ws !== s) return;
        var m;
        try { m = JSON.parse(e.data); } catch (_) { return; }
        gotMessage = true;
        if (!streamLive) {
          streamLive = true;
          clearTimeout(stateTimer);
          if (stateController) stateController.abort();
        }
        if (m.ev) applyState(m.ev);
        else if (wsWait[m.id]) { var f = wsWait[m.id]; delete wsWait[m.id]; f(m); }
      };
      s.onclose = function () {
        if (ws !== s) return;
        endSocket();
        // a socket that never spoke (old firmware, refused, blocked) is given up for this page
        if (!gotMessage) wsFailed = true;
        if (document.hidden) return;
        refreshState();
        clearTimeout(retryTimer);
        if (wsFailed) startSse(); else retryTimer = setTimeout(startEvents, 3000);
      };
    }
    function startSse() {
      if (stale || stream || document.hidden || typeof TextDecoder === 'undefined') return;
      var conn = { controller: new AbortController(), watchdog: null };
      stream = conn;
      function armWatchdog() {
        clearTimeout(conn.watchdog);
        conn.watchdog = setTimeout(function () { conn.controller.abort(); }, 5500);
      }
      function finish() {
        clearTimeout(conn.watchdog);
        if (stream !== conn) return;
        stream = null;
        streamLive = false;
        if (document.hidden) return;
        refreshState();
        clearTimeout(retryTimer);
        retryTimer = setTimeout(startEvents, 8000);
      }
      armWatchdog();
      F('/ui/events', conn.controller.signal).then(function (r) {
        if (!r.ok || !r.body || !r.body.getReader ||
            (r.headers.get('Content-Type') || '').indexOf('text/event-stream') !== 0) throw new Error('No event stream');
        var reader = r.body.getReader();
        var decoder = new TextDecoder();
        var buffer = '';
        function next() {
          return reader.read().then(function (part) {
            if (part.done || stream !== conn) return;
            armWatchdog();
            if (!streamLive) {
              streamLive = true;
              clearTimeout(stateTimer);
              if (stateController) stateController.abort();
            }
            buffer += decoder.decode(part.value, { stream: true });
            if (buffer.length > 65536) { conn.controller.abort(); throw new Error('Event too large'); }
            var split;
            while ((split = buffer.indexOf('\n\n')) >= 0) {
              var event = buffer.slice(0, split);
              buffer = buffer.slice(split + 2);
              if (event.indexOf('data: ') === 0) applyState(JSON.parse(event.slice(6)));
            }
            return next();
          });
        }
        return next();
      }).then(finish, function () { conn.controller.abort(); finish(); });
    }
    function stopEvents() {
      clearTimeout(retryTimer);
      if (ws) {
        var s = ws;
        endSocket();
        s.close();
      }
      if (stream) {
        var conn = stream;
        stream = null;
        streamLive = false;
        clearTimeout(conn.watchdog);
        conn.controller.abort();
      }
    }
    if (tags.length || modelVersion) {
      document.addEventListener('visibilitychange', function () {
        if (document.hidden) {
          stopEvents();
          if (!stateBusy) scheduleState(1500);
        } else { refreshState(); startEvents(); }
      });
      pollState();
      startEvents();
    }

    var telemetryT = 0, telemetryL = 0, telemetryTimer, telemetryBusy = false;
    var deviceClock, sourceEpoch;
    function telemetryNext(delay) {
      clearTimeout(telemetryTimer);
      telemetryTimer = setTimeout(readTelemetry, delay);
    }
    function readTelemetry() {
      if (stale || telemetryBusy || !(trendMask || logMask)) return;
      if (document.hidden) { telemetryNext(500); return; }
      telemetryBusy = true;
      var uri = '/ui/stream?tm=' + trendMask + '&lm=' + logMask + '&t=' + telemetryT + '&l=' + telemetryL;
      function accept(m) {
        if (!m || !Array.isArray(m.trend) || !Array.isArray(m.log) || !Number.isSafeInteger(m.t) ||
            !Number.isSafeInteger(m.l) || !Number.isFinite(m.now)) throw new Error('invalid stream');
        var now = m.now >>> 0;
        if (!deviceClock || m.treset || m.lreset) {
          deviceClock = { last: now, extended: now };
          sourceEpoch = Date.now() - now;
          if (m.treset) Object.keys(trendTags).forEach(function (tag) { panel.history[tag] = []; });
        } else {
          deviceClock.extended += (now - deviceClock.last) >>> 0;
          deviceClock.last = now;
        }
        function stamp(ms) { return sourceEpoch + deviceClock.extended - ((now - (ms >>> 0)) >>> 0); }
        var points = Object.create(null), logs = Object.create(null);
        m.trend.forEach(function (p) {
          var tag = trendRows[p[0]];
          if (tag !== undefined) (points[tag] || (points[tag] = [])).push([stamp(p[1]), p[2]]);
        });
        m.log.forEach(function (p) {
          var tag = logRows[p[0]];
          if (tag !== undefined) (logs[tag] || (logs[tag] = [])).push([stamp(p[1]), p[2]]);
        });
        Object.keys(trendTags).forEach(function (tag) {
          if (points[tag] || m.tlost || m.treset) panel.appendTrendSamples(tag, points[tag] || [], !!(m.tlost || m.treset));
        });
        Object.keys(logTags).forEach(function (tag) {
          var rows = logs[tag] || [];
          if (m.llost || m.lreset) rows.unshift([Date.now(), m.lreset ? '[Перезапуск контроллера]' : '[Пропуск событий: ' + m.llost + ']']);
          if (rows.length) panel.appendLogEvents(tag, rows);
        });
        telemetryT = m.t; telemetryL = m.l;
        return m.more ? 10 : 100;
      }
      function finish(m) {
        var delay = 1000;
        try { delay = accept(m); } catch (e) {}
        telemetryBusy = false;
        if (!stale) telemetryNext(delay);
      }
      function http() {
        var controller = new AbortController(), timeout = setTimeout(function () { controller.abort(); }, 3000);
        F(uri, controller.signal).then(function (r) {
          if (!r.ok || !checkModel(r.headers.get('X-Crab-Model'))) throw new Error('stream unavailable');
          return r.json();
        }).then(function (m) { clearTimeout(timeout); finish(m); }, function () { clearTimeout(timeout); finish(null); });
      }
      if (wsOpen && ws) wsCall(uri, function (ok, m) {
        if (!ok) { http(); return; }
        try { finish(JSON.parse(m.b)); } catch (e) { finish(null); }
      }); else http();
    }
    if (trendMask || logMask) telemetryNext(0);

    var histories = [];
    (model.widgets || []).forEach(function (w, wi) {
      if (w.type !== 'trend') return;
      chartNames(w).forEach(function (tag, si) {
      var idx = idxByTag[tag];
      if (!Number.isInteger(idx) || idx < 0 || idx >= 32) return;
      function loadHist() {
        if (stale) return;
        var requested = Date.now();
        F('/ui/hist?i=' + idx)
          .then(function (r) {
            if (!r.ok || !checkModel(r.headers && r.headers.get('X-Crab-Model'))) return;
            return r.json();
          })
          .then(function (pts) {
            if (stale || !Array.isArray(pts) || !pts.length || !panel.history) return;
            var live = panel.history[tag] || [];
            var samplePeriod = rawTagMap[tag] && rawTagMap[tag].s;
            var step = Math.max(1, Math.floor(samplePeriod || (raw.i && raw.i[idx] && raw.i[idx].s) || 1)) * 1000;
            var end = live.length ? Math.min(requested, live[0][0] - step) : requested;
            panel.history[tag] = pts.map(function (value, i) {
              return [end - (pts.length - 1 - i) * step, value];
            }).concat(live);
            if (panel._refresh) panel._refresh(w.id);
          })
          .catch(function () {});
      }
      histories.push({ page: w.page || 0, delay: 600 + 100 * ((wi + si) % 10), load: loadHist });
      });
    });
    if (histories.length) {
      function loadVisibleHistory() {
        histories.forEach(function (h) {
          if (h.page !== (panel.page || 0) || h.queued || h.loaded) return;
          h.queued = true;
          setTimeout(function () {
            h.queued = false;
            if (h.page !== (panel.page || 0)) return;
            h.loaded = true;
            h.load();
          }, h.delay);
        });
      }
      var renderPage = panel.render;
      panel.render = function () {
        var result = renderPage.apply(this, arguments);
        loadVisibleHistory();
        return result;
      };
      loadVisibleHistory();
    }

    if (model.system !== false) {
      // The device owns the system card. Never render the designer's model summary.
      var el = CL.util.el;
      var card = el('div', 'cl-sys');
      card.appendChild(el('div', 'cl-sys-h', 'Система'));
      var fields = [
        ['ip', 'IP-адрес'], ['mac', 'MAC'], ['rssi', 'Сигнал Wi-Fi'],
        ['up', 'Аптайм'], ['chip', 'Чип'], ['heap', 'Память (свободно)'],
        ['flash', 'Флеш'], ['app', 'Прошивка'], ['build', 'Сборка']
      ];
      var cells = {};
      fields.forEach(function (f) {
        var row = el('div', 'cl-sys-r');
        row.style.gap = '12px';
        row.appendChild(el('span', 'cl-sys-k', f[1]));
        var cell = cells[f[0]] = el('span', 'cl-sys-v', '—');
        cell.style.cssText = 'text-align:right;overflow-wrap:anywhere;min-width:0';
        row.appendChild(cell);
        card.appendChild(row);
      });
      var control = el('label', 'cl-sys-r');
      control.appendChild(el('span', 'cl-sys-k', 'WebSocket, мс'));
      var interval = el('input', 'cl-sys-v');
      interval.type = 'number';
      interval.min = '10';
      interval.max = '1000';
      interval.value = String(wsMs);
      interval.title = 'Интервал проверки изменений от 10 до 1000 мс';
      interval.onchange = function () {
        var next = Number(interval.value);
        if (!validInterval(next)) { interval.value = String(wsMs); return; }
        if (next === wsMs) return;
        wsMs = next;
        try { localStorage.setItem('crabWsMs', String(next)); } catch (e) {}
        if (tags.length && !wsFailed) {
          stopEvents();
          refreshState();
          startEvents();
        }
      };
      control.appendChild(interval);
      card.appendChild(control);
      var infoBusy = false;
      function loadInfo() {
        if (panel.page !== -1 || document.hidden || infoBusy) return;
        infoBusy = true;
        var controller = new AbortController();
        var timeout = setTimeout(function () { controller.abort(); }, 4000);
        F('/ui/info', controller.signal)
          .then(function (r) {
            if (!r.ok) throw new Error('info request failed');
            return r.json();
          })
          .then(function (d) {
            var s = d.up | 0;
            cells.ip.textContent = d.ip || '';
            cells.mac.textContent = d.mac || '';
            cells.rssi.textContent = (d.rssi || 0) + ' дБм';
            cells.up.textContent = Math.floor(s / 86400) + ' д ' + Math.floor(s / 3600) % 24 + ' ч ' + Math.floor(s / 60) % 60 + ' мин';
            cells.chip.textContent = (d.chip || '') + ', ' + (d.cpu || 0) + ' МГц';
            cells.heap.textContent = Math.round((d.heap || 0) / 1024) + ' из ' + Math.round((d.heapAll || 0) / 1024) + ' КБ';
            cells.flash.textContent = Math.round((d.flash || 0) / 1048576) + ' МБ';
            cells.app.textContent = d.sketch > 0 && d.free >= 0
              ? Math.ceil(d.sketch / 1024) + ' КБ, свободно ' + (d.free > 0 && d.free < 1024 ? '< 1' : Math.floor(d.free / 1024)) + ' КБ'
              : 'Нет данных';
            cells.build.textContent = d.build || '';
          })
          .catch(function () {
            fields.forEach(function (f) { cells[f[0]].textContent = '—'; });
          })
          .finally(function () { clearTimeout(timeout); infoBusy = false; });
      }
      panel._renderSystem = function () {
        this.deck.appendChild(card);
        loadInfo();
      };
      if (panel.page === -1) panel.render();
      setInterval(loadInfo, 2000);
    }
  }

  F('/ui/layout')
    .then(function (r) {
      if (r.status === 403) { showLogin(K !== ''); throw 0; }
      modelVersion = r.headers && r.headers.get('X-Crab-Model');
      return r.json();
    })
    .then(start)
    .catch(function () {});
})();
