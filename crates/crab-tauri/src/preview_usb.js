(function () {
  'use strict';
  window.startUsbPreview = function (panel, model, bar) {
    var key = location.hash.slice(1);
    var root = document.getElementById('panel');
    var session = null, connected = false, writable = new Set(), generation = 0;
    var writes = Promise.resolve();
    var pending = new Map();
    panel.opts.writeHoldMs = 250;
    root.inert = true;
    function status(message, css) {
      bar.hidden = false;
      bar.textContent = message;
      bar.className = css;
    }
    function invalidate() {
      session = null;
      connected = false;
      generation++;
      writable.clear();
      pending.clear();
    }
    function failed() {
      invalidate();
      root.inert = true;
      panel.setDisconnected();
      status('USB · ожидание отладки…', 'err');
    }
    async function request(path, body) {
      var controller = new AbortController();
      var timer = setTimeout(function () { controller.abort(); }, 1800);
      try {
        var response = await fetch(path, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json', 'X-Crab-Preview': key },
          body: JSON.stringify(body), cache: 'no-store', signal: controller.signal
        });
        if (!response.ok) throw new Error('HTTP ' + response.status);
        return await response.json();
      } finally { clearTimeout(timer); }
    }
    panel.onWrite(function (d) {
      if (!connected || !writable.has(d.widget)) return;
      var r = CL.guardWrite(model, d.tag, d.value);
      if (!r.ok) return;
      var current = generation;
      // Collapse slider drags while preserving the order of button edges.
      var command = { session: session, widget: d.widget, value: r.value };
      if (typeof r.value === 'number') {
        var queued = pending.get(d.widget);
        if (queued) { queued.value = r.value; return; }
        pending.set(d.widget, command);
      }
      writes = writes.then(async function () {
        if (pending.get(d.widget) === command) pending.delete(d.widget);
        if (!connected || current !== generation || !writable.has(d.widget)) return;
        try { await request('/api/usb/write', command); }
        catch (_) { if (current === generation) failed(); }
      });
    });
    async function poll() {
      var current = generation;
      try {
        var frame = await request('/api/usb/values', {});
        if (current !== generation) return;
        if (!frame || !frame.session || !frame.values || !Array.isArray(frame.writable)) throw new Error('Invalid frame');
        if (session !== frame.session) {
          invalidate();
          session = frame.session;
        }
        writable = new Set(frame.writable);
        var batch = Object.create(null);
        model.widgets.forEach(function (w) {
          var instance = panel.instances[w.id];
          if (instance && instance.el && ['switch','button','slider','setpoint','select','text_input','net'].includes(w.type)) {
            instance.el.inert = !writable.has(w.id);
          }
          if (w.type === 'trend') {
            var chartBind = Object.assign({value: w.id}, w.bind || {});
            Object.keys(chartBind).forEach(function (key) {
              if (key !== 'value' && !/^value([2-9]|[1-9][0-9]+)$/.test(key)) return;
              var name = chartBind[key];
              if (!name) return;
              var id = key === 'value' ? w.id : name;
              var value = frame.values[id];
              batch[name] = value == null ? { value: null, quality: 'bad' } : value;
            });
          } else if (Object.prototype.hasOwnProperty.call(frame.values, w.id)) {
            var value = frame.values[w.id];
            batch[(w.bind && w.bind.value) || w.id] = value == null ? { value: null, quality: 'bad' } : value;
          }
        });
        panel.update({ values: batch });
        connected = true;
        root.inert = false;
        status('USB ' + (frame.port || '') + ' · форсировка', 'ok');
      } catch (_) { if (current === generation) failed(); }
      finally { setTimeout(poll, 200); }
    }
    status('USB · подключение…', '');
    poll();
  };
})();
