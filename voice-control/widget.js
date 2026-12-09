const collector = require('./collector.js');

// Live tile for the always-on voice pipeline (Rust: src-tauri/src/voice).
// The pipeline pushes voice-state events; the tile re-reads its status on
// each one instead of polling.
let host = null;
let lastData = null;
if (window.Jarvis) {
  const refresh = () => host && collector.getStatus().then((d) => render(host, d)).catch(() => {});
  window.Jarvis.listen('voice-state', refresh);
  window.Jarvis.listen('voice-reply', refresh);
}

const STATE_LABEL = {
  loading: 'LOADING MODELS',
  listening: 'LISTENING FOR WAKE WORD',
  awake: 'AWAKE - GO AHEAD',
  hearing: 'HEARING YOU',
  thinking: 'THINKING',
  speaking: 'SPEAKING',
  muted: 'MUTED',
  disabled: 'DISABLED',
  error: 'ERROR',
};

const esc = (s) => String(s == null ? '' : s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));

function render(container, data) {
  host = container;
  if (!data) {
    container.innerHTML = `<div class="node-empty">NO SIGNAL</div>`;
    return;
  }
  lastData = data;
  const m = data.metrics || {};
  const state = m.state || data.state;
  const pill = state === 'error' || state === 'muted' || state === 'disabled' ? 'status-offline' : 'status-online';
  const wake = (m.wakeWords || ['jarvis']).map((w) => w.toUpperCase()).join(' / ');

  container.innerHTML = `
    <div class="stat-block">
      <div class="status-pill ${pill}">${esc(STATE_LABEL[state] || String(state).toUpperCase())}</div>
      ${m.detail ? `<div class="foot-line">${esc(m.detail)}</div>` : ''}
      <div class="row"><span class="row-label">WAKE WORD</span><span class="row-value">${esc(wake)}</span></div>
      <div class="row"><span class="row-label">MIC</span><span class="row-value">${esc(m.device || '-')}</span></div>
      <div class="row"><span class="row-label">VOICE</span><span class="row-value">${esc(m.engine || '-')}</span></div>
      <div class="row"><span class="row-label">HEARD</span><span class="row-value">${esc(m.lastHeard || '-')}</span></div>
      <div class="row"><span class="row-label">REPLY</span><span class="row-value">${esc(m.lastReply || '-')}</span></div>
      <div class="row"><span class="row-label">BRAIN</span><span class="row-value">${m.aiBackend === 'claude-code' ? 'CLAUDE SUBSCRIPTION' : 'API KEY'}</span></div>
      ${m.aiReady ? '' : '<div class="foot-line">no brain configured - install Claude Code or add an API key in Settings</div>'}
      <div class="btn-row">
        <button class="hud-btn" data-a="mute">${m.muted ? 'UNMUTE' : 'MUTE'}</button>
        <button class="hud-btn" data-a="test">TEST VOICE</button>
        <button class="hud-btn" data-a="stop">STOP</button>
      </div>
      <form class="btn-row" data-a="ask">
        <input class="hud-input" type="text" placeholder="type to Jarvis..." />
      </form>
    </div>
  `;

  container.querySelector('[data-a="mute"]').addEventListener('click', () => collector.toggleMute());
  container.querySelector('[data-a="test"]').addEventListener('click', () => collector.testVoice());
  container.querySelector('[data-a="stop"]').addEventListener('click', () => collector.stopSpeaking());
  container.querySelector('form[data-a="ask"]').addEventListener('submit', (e) => {
    e.preventDefault();
    const input = e.target.querySelector('input');
    const text = input.value.trim();
    if (!text) return;
    input.value = '';
    input.blur();
    collector.ask(text);
  });
}

module.exports = { render };
