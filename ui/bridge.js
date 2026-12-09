// Thin wrapper over Tauri's global API + the helpers widget.js files used to
// get from the Electron renderer (jarvisToast / jarvisPrompt).
(function () {
  const T = window.__TAURI__;
  const invoke = (cmd, args) => T.core.invoke(cmd, args);
  const listen = (ev, fn) => T.event.listen(ev, (e) => fn(e.payload));
  const win = () => T.window.getCurrentWindow();

  async function initTheme() {
    const t = await invoke('get_theme');
    JarvisTheme.applyTheme(t.theme, t.mode);
    document.body.classList.toggle('locked', !!t.locked);
    document.body.classList.toggle('edit-mode', !t.locked);
    listen('theme-changed', (p) => JarvisTheme.applyTheme(p.theme, p.mode));
    listen('widgets-locked', (locked) => {
      document.body.classList.toggle('locked', !!locked);
      document.body.classList.toggle('edit-mode', !locked);
    });
    return t;
  }

  window.jarvisToast = (title, body) => invoke('toast', { title: String(title), body: String(body || '') });

  // In-DOM prompt (resolves null on cancel, '' on blank-confirm).
  window.jarvisPrompt = function (message, defaultValue = '') {
    return new Promise((resolve) => {
      const overlay = document.createElement('div');
      overlay.className = 'jarvis-modal-overlay';
      overlay.innerHTML = `
        <div class="jarvis-modal">
          <div class="jarvis-modal-message"></div>
          <input type="text" class="app-picker-search jarvis-modal-input" />
          <div class="btn-row">
            <button class="hud-btn" data-action="ok">OK</button>
            <button class="hud-btn" data-action="cancel">CANCEL</button>
          </div>
        </div>`;
      overlay.querySelector('.jarvis-modal-message').textContent = message;
      document.body.appendChild(overlay);
      const input = overlay.querySelector('input');
      input.value = defaultValue;
      win().setFocus().catch(() => {});
      setTimeout(() => { input.focus(); input.select(); }, 30);
      const finish = (v) => { overlay.remove(); resolve(v); };
      overlay.querySelector('[data-action="ok"]').onclick = () => finish(input.value.trim());
      overlay.querySelector('[data-action="cancel"]').onclick = () => finish(null);
      input.addEventListener('keydown', (e) => {
        if (e.key === 'Enter') finish(input.value.trim());
        if (e.key === 'Escape') finish(null);
      });
    });
  };

  window.Jarvis = { invoke, listen, win, initTheme };
})();
