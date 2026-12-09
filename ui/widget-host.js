// Hosts one node's widget.js in its own desktop window. widget.js files were
// written for Electron's renderer (CommonJS + require('./collector.js')), so
// they get a tiny CommonJS shim here: `collector.foo(a, b)` becomes an
// invoke('node_action') round-trip to the node's Rust implementation.
(async function () {
  const { invoke, listen, win } = window.Jarvis;
  const params = new URLSearchParams(location.search);
  const node = params.get('node');
  const popup = params.get('popup') === '1';
  document.body.classList.toggle('popup', popup);

  const bodyEl = document.getElementById('body');
  const headEl = document.getElementById('head');
  const theme = await window.Jarvis.initTheme();
  let locked = !!theme.locked;
  listen('widgets-locked', (l) => (locked = !!l));

  // ---- CommonJS shim for widget.js
  const toWire = (a) => (typeof a === 'function' ? null : a);
  const collector = new Proxy({}, {
    get(_, prop) {
      if (prop === 'then' || typeof prop === 'symbol') return undefined;
      return (...args) => invoke('node_action', { node, action: String(prop), args: args.map(toWire) });
    },
  });
  const electron = {
    shell: {
      openExternal: (u) => invoke('open_external', { target: String(u) }),
      openPath: (p) => invoke('open_external', { target: String(p) }),
    },
    ipcRenderer: {
      invoke: (ch) => (ch === 'pick-path' ? invoke('pick_path') : Promise.resolve(null)),
      send() {},
      on() {},
    },
    clipboard: { writeText: (t) => navigator.clipboard.writeText(String(t)) },
  };
  const pathShim = {
    basename: (p, ext) => {
      const b = String(p).split(/[\\/]/).pop();
      return ext && b.endsWith(ext) ? b.slice(0, -ext.length) : b;
    },
    join: (...parts) => parts.join(String.fromCharCode(92)),
  };
  function shimRequire(name) {
    if (/collector(\.js)?$/.test(name)) return collector;
    if (name === 'electron') return electron;
    if (name === 'path') return pathShim;
    throw new Error(`widget.js require('${name}') is not available in the Rust build`);
  }

  // ---- load manifest + widget code
  let widget;
  try {
    const manifest = await invoke('node_manifest', { node });
    document.getElementById('title').textContent = manifest.label;
    document.title = manifest.label;
    const src = await invoke('widget_source', { node });
    const module = { exports: {} };
    new Function('module', 'exports', 'require', '__dirname', src + `\n//# sourceURL=${node}/widget.js`)(
      module, module.exports, shimRequire, node
    );
    widget = module.exports;
  } catch (err) {
    bodyEl.innerHTML = `<div class="node-empty">WIDGET LOAD ERROR: ${String(err.message || err)}</div>`;
    return;
  }

  // ---- rendering (deferred while the user is typing into the widget)
  let pending = null;
  function typing() {
    const a = document.activeElement;
    return a && bodyEl.contains(a) && /^(INPUT|TEXTAREA|SELECT)$/.test(a.tagName);
  }
  function render(data) {
    if (typing() || document.querySelector('.jarvis-modal-overlay') || bodyEl.querySelector('.app-picker')) {
      pending = data;
      return;
    }
    pending = null;
    try {
      widget.render(bodyEl, data);
    } catch (err) {
      bodyEl.innerHTML = `<div class="node-empty">RENDER ERROR: ${String(err.message || err)}</div>`;
      console.error(err);
    }
  }
  document.addEventListener('focusout', () => setTimeout(() => pending && !typing() && render(pending), 50));
  document.addEventListener('click', () => setTimeout(() => pending && !typing() && !document.querySelector('.jarvis-modal-overlay') && !bodyEl.querySelector('.app-picker') && render(pending), 300));

  listen('node-data', (p) => {
    if (p.node === node) render(p.data);
  });
  render(await invoke('node_data', { node }));

  // ---- chrome: drag, resize, refresh, close
  headEl.addEventListener('mousedown', (e) => {
    if (e.button !== 0 || e.target.classList.contains('head-btn')) return;
    if (!locked || popup) win().startDragging();
  });
  document.getElementById('grip').addEventListener('mousedown', (e) => {
    if (e.button === 0 && !locked) win().startResizeDragging('SouthEast');
  });
  document.getElementById('refresh').addEventListener('click', async () => {
    bodyEl.style.opacity = '0.5';
    render(await invoke('node_action', { node, action: '__refresh__', args: [] }).catch(() => null) || (await invoke('node_data', { node })));
    bodyEl.style.opacity = '';
  });
  document.getElementById('close').addEventListener('click', () => {
    if (popup) win().close();
    else invoke('set_widget_enabled', { node, enabled: false });
  });
  if (popup) {
    document.getElementById('close').classList.remove('edit-only');
    document.addEventListener('keydown', (e) => e.key === 'Escape' && win().close());
  }
})();
