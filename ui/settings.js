(async function () {
  const { invoke, listen } = window.Jarvis;
  const $ = (id) => document.getElementById(id);
  await window.Jarvis.initTheme();

  const KEY_INFO = {
    ANTHROPIC_API_KEY: 'Claude API - only needed for the "API key" brain (the subscription brain needs no key)',
    ELEVENLABS_API_KEY: 'ElevenLabs voice (optional - Piper is used without it)',
    ELEVENLABS_VOICE_ID: 'ElevenLabs voice id (optional, default "Daniel")',
  };

  let s = await invoke('get_settings');

  function renderKeys() {
    $('env-path').textContent = s.home + '\\.env';
    $('keys').innerHTML = Object.keys(s.env)
      .map((k) => `
        <div class="s-key ${KEY_INFO[k] ? 'primary' : ''}">
          <div class="s-key-name">${k}<span class="${s.env[k] ? 'ok' : 'missing'}">${s.env[k] ? 'SET' : 'NOT SET'}</span></div>
          ${KEY_INFO[k] ? `<div class="s-note">${KEY_INFO[k]}</div>` : ''}
          <form class="s-inline" data-key="${k}">
            <input type="password" autocomplete="off" placeholder="${s.env[k] ? 'replace value...' : 'paste value...'}" />
            <button class="hud-btn" type="submit">SAVE</button>
          </form>
        </div>`)
      .join('');
    $('keys').querySelectorAll('form').forEach((f) =>
      f.addEventListener('submit', async (e) => {
        e.preventDefault();
        const input = f.querySelector('input');
        if (!input.value.trim()) return;
        try {
          await invoke('set_env_key', { key: f.dataset.key, value: input.value });
          input.value = '';
          s = await invoke('get_settings');
          renderKeys();
        } catch (err) {
          alert(String(err));
        }
      })
    );
  }

  function renderVoice() {
    const v = s.config.voice;
    $('v-enabled').checked = v.enabled;
    $('v-muted').checked = v.muted;
    $('v-device').innerHTML = ['<option value="">system default</option>']
      .concat(s.mics.map((m) => `<option ${m === v.input_device ? 'selected' : ''}>${m.replace(/</g, '&lt;')}</option>`))
      .join('');
    $('v-wake').value = v.wake_words.join(', ');
    $('v-followup').value = v.followup_secs;
    $('v-stt').value = v.whisper_model;
    $('v-tts').value = v.tts === 'piper' ? 'piper' : 'auto';
    $('v-vad').value = v.vad_threshold;
    $('a-backend').value = s.config.ai.backend || 'auto';
    $('a-model').value = s.config.ai.model;
    $('a-effort').value = s.config.ai.effort;
    $('b-time').value = s.config.briefing_time;
  }

  const save = (section, patch) => invoke('update_config', { section, patch }).then((c) => (s.config = c)).catch((e) => alert(String(e)));
  const bindVoice = (id, ev, fn) => $(id).addEventListener(ev, () => save('voice', fn($(id))));
  bindVoice('v-enabled', 'change', (el) => ({ enabled: el.checked }));
  bindVoice('v-muted', 'change', (el) => ({ muted: el.checked }));
  bindVoice('v-device', 'change', (el) => ({ input_device: el.value }));
  bindVoice('v-wake', 'change', (el) => ({ wake_words: el.value.split(',').map((w) => w.trim()).filter(Boolean) }));
  bindVoice('v-followup', 'change', (el) => ({ followup_secs: Math.max(0, Number(el.value) || 0) }));
  bindVoice('v-stt', 'change', (el) => ({ whisper_model: el.value }));
  bindVoice('v-tts', 'change', (el) => ({ tts: el.value }));
  bindVoice('v-vad', 'change', (el) => ({ vad_threshold: Number(el.value) }));
  $('a-backend').addEventListener('change', (e) => save('ai', { backend: e.target.value }).then(() => invoke('reset_conversation')));
  $('a-model').addEventListener('change', (e) => save('ai', { model: e.target.value }).then(() => invoke('reset_conversation')));
  $('a-effort').addEventListener('change', (e) => save('ai', { effort: e.target.value }).then(() => invoke('reset_conversation')));
  $('b-time').addEventListener('change', (e) => e.target.value && save('briefing_time', e.target.value));
  $('v-test').addEventListener('click', () => invoke('voice_test'));
  $('v-reset').addEventListener('click', () => invoke('reset_conversation'));

  function renderAppearance() {
    const { ACCENTS } = window.JarvisTheme;
    $('accents').innerHTML = Object.entries(ACCENTS)
      .map(([name, hex]) => `<button class="s-swatch ${name === s.config.theme ? 'active' : ''}" data-theme="${name}" title="${name}" style="background:${hex}"></button>`)
      .join('');
    $('accents').querySelectorAll('.s-swatch').forEach((b) =>
      b.addEventListener('click', async () => {
        s.config.theme = b.dataset.theme;
        await invoke('set_theme', { theme: s.config.theme, mode: s.config.mode });
        renderAppearance();
      })
    );
    $('t-mode').value = s.config.mode;
    $('w-locked').checked = s.config.locked;
    $('w-hidden').checked = s.config.widgets_hidden;
    $('autostart').checked = s.config.autostart;
  }
  $('t-mode').addEventListener('change', (e) => {
    s.config.mode = e.target.value;
    invoke('set_theme', { theme: s.config.theme, mode: s.config.mode });
  });
  $('w-locked').addEventListener('change', (e) => invoke('set_locked', { locked: e.target.checked }));
  $('w-hidden').addEventListener('change', (e) => invoke('set_widgets_hidden', { hidden: e.target.checked }));
  $('autostart').addEventListener('change', (e) =>
    invoke('set_autostart', { enabled: e.target.checked }).catch((err) => {
      alert(String(err));
      e.target.checked = !e.target.checked;
    })
  );

  function renderNodes() {
    const widgets = s.config.widgets || {};
    $('nodes').innerHTML = s.nodes
      .map((n) => `
        <label class="s-check s-node">
          <input type="checkbox" data-node="${n.id}" ${widgets[n.id] && widgets[n.id].enabled ? 'checked' : ''} />
          ${n.label}
        </label>`)
      .join('');
    $('nodes').querySelectorAll('input').forEach((i) =>
      i.addEventListener('change', () => invoke('set_widget_enabled', { node: i.dataset.node, enabled: i.checked }))
    );
  }

  function renderVoiceState(v) {
    const label = v.state + (v.detail ? ' - ' + v.detail : '');
    $('voice-state').textContent = label.toUpperCase();
    $('voice-state').className = 's-voice-state ' + v.state;
  }

  renderKeys();
  renderVoice();
  renderAppearance();
  renderNodes();
  renderVoiceState(s.voice);
  listen('voice-state', () => invoke('voice_status').then(renderVoiceState));
  listen('widgets-locked', (l) => ($('w-locked').checked = !!l));
  window.addEventListener('focus', async () => {
    s = await invoke('get_settings');
    renderNodes();
    $('w-hidden').checked = s.config.widgets_hidden;
    $('v-muted').checked = s.config.voice.muted;
  });
})();
