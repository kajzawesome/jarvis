// Jarvis's face: an arc-reactor orb driven by the voice pipeline's state
// and mic level, live captions, a type-a-command box (Ctrl+Alt+Space), and
// the toast feed. Shows itself when something happens, fades out after.
(async function () {
  const { invoke, listen, win } = window.Jarvis;
  await window.Jarvis.initTheme();
  const $ = (id) => document.getElementById(id);
  const stateEl = $('state'), detailEl = $('detail'), heardEl = $('heard'), replyEl = $('reply'), input = $('input');

  const LABELS = {
    loading: 'INITIALISING', listening: 'STANDING BY', awake: 'LISTENING', hearing: 'LISTENING',
    thinking: 'PROCESSING', speaking: 'SPEAKING', muted: 'MICROPHONE MUTED', disabled: 'VOICE DISABLED', error: 'VOICE OFFLINE',
  };
  let state = 'loading';
  let level = 0;
  let shown = false;
  let inputMode = false;
  let hideTimer = null;
  let lastActivity = Date.now();

  // ---------------------------------------------------------------- visibility
  async function show(withInput) {
    lastActivity = Date.now();
    if (withInput) {
      inputMode = true;
      document.body.classList.add('input');
    }
    if (!shown) {
      shown = true;
      await win().show();
    }
    await win().setIgnoreCursorEvents(!inputMode);
    document.body.classList.add('shown');
    if (inputMode) {
      await win().setFocus();
      setTimeout(() => input.focus(), 30);
    }
    scheduleHide();
  }

  function hide() {
    shown = false;
    inputMode = false;
    document.body.classList.remove('shown', 'input');
    heardEl.textContent = '';
    replyEl.textContent = '';
    replyEl.classList.remove('error');
    setTimeout(() => !shown && invoke('overlay_hide'), 260);
  }

  function busy() {
    return ['thinking', 'speaking', 'hearing', 'awake'].includes(state) || $('toasts').children.length > 0;
  }

  function scheduleHide() {
    clearTimeout(hideTimer);
    hideTimer = setTimeout(() => {
      if (inputMode && document.activeElement === input && input.value) return scheduleHide();
      if (busy() || Date.now() - lastActivity < 6000) return scheduleHide();
      hide();
    }, 1500);
  }

  // ---------------------------------------------------------------- events
  function setState(s, detail) {
    state = s;
    stateEl.textContent = LABELS[s] || s.toUpperCase();
    if (detail !== undefined) detailEl.textContent = detail || '';
    if (['thinking', 'speaking', 'hearing', 'awake'].includes(s)) show(false);
    lastActivity = Date.now();
  }

  listen('voice-state', (p) => setState(p.state, p.detail));
  listen('voice-level', (l) => (level = Math.min(1, l * 9)));
  listen('voice-transcript', (p) => {
    if (p.accepted) heardEl.textContent = p.text;
  });
  listen('voice-request', (p) => {
    heardEl.textContent = p.text;
    replyEl.textContent = '';
    replyEl.classList.remove('error');
    show(false);
  });
  listen('voice-reply', (p) => {
    if (p.fresh) {
      replyEl.textContent = '';
      replyEl.classList.remove('error');
    }
    if (p.error) {
      replyEl.textContent = p.text;
      replyEl.classList.add('error');
    } else if (p.text) {
      replyEl.textContent += p.text;
      replyEl.scrollTop = replyEl.scrollHeight;
    }
    show(false);
  });
  listen('toast', (p) => {
    const el = document.createElement('div');
    el.className = 'toast';
    el.innerHTML = '<div class="toast-title"></div><div class="toast-body"></div>';
    el.querySelector('.toast-title').textContent = p.title;
    el.querySelector('.toast-body').textContent = p.body || '';
    $('toasts').prepend(el);
    while ($('toasts').children.length > 4) $('toasts').lastChild.remove();
    setTimeout(() => { el.remove(); scheduleHide(); }, 6500);
    show(false);
  });
  listen('overlay-open', (p) => show(!!p.input));

  $('ask').addEventListener('submit', (e) => {
    e.preventDefault();
    const text = input.value.trim();
    if (!text) return;
    input.value = '';
    invoke('voice_submit', { text });
  });
  input.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') {
      input.value = '';
      invoke('voice_stop');
      hide();
    }
  });
  window.addEventListener('blur', () => {
    if (inputMode && !input.value) {
      inputMode = false;
      document.body.classList.remove('input');
      win().setIgnoreCursorEvents(true);
      scheduleHide();
    }
  });

  const st = await invoke('voice_status');
  setState(st.state, st.detail);

  // ---------------------------------------------------------------- orb
  const cv = $('orb');
  const ctx = cv.getContext('2d');
  let t = 0;
  let smooth = 0;
  function css(name) {
    return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  }
  function frame() {
    requestAnimationFrame(frame);
    if (!shown) return;
    t += 1 / 60;
    const target = ['hearing', 'awake'].includes(state) ? level : state === 'speaking' ? 0.35 + 0.25 * Math.sin(t * 9) : 0;
    smooth += (target - smooth) * 0.2;
    level *= 0.9;
    const rgb = state === 'error' ? '255, 85, 102' : state === 'muted' ? '140, 140, 140' : css('--green-rgb');
    const c = cv.width / 2;
    ctx.clearRect(0, 0, cv.width, cv.height);

    // outer segmented ring
    const spin = state === 'thinking' ? t * 2.4 : t * 0.4;
    ctx.lineWidth = 6;
    for (let i = 0; i < 12; i++) {
      const a0 = spin + (i * Math.PI) / 6;
      ctx.strokeStyle = `rgba(${rgb}, ${0.35 + 0.5 * ((i + Math.floor(t * 6)) % 12 === 0 ? 1 : 0.4)})`;
      ctx.beginPath();
      ctx.arc(c, c, 104, a0, a0 + Math.PI / 8);
      ctx.stroke();
    }
    // counter-rotating thin ring
    ctx.lineWidth = 2;
    ctx.strokeStyle = `rgba(${rgb}, 0.55)`;
    ctx.setLineDash([4, 10]);
    ctx.beginPath();
    ctx.arc(c, c, 88, -t * 0.8, -t * 0.8 + Math.PI * 2);
    ctx.stroke();
    ctx.setLineDash([]);
    // voice-reactive ring
    const r = 58 + smooth * 26;
    ctx.lineWidth = 3 + smooth * 6;
    ctx.strokeStyle = `rgba(${rgb}, ${0.6 + smooth * 0.4})`;
    ctx.beginPath();
    ctx.arc(c, c, r, 0, Math.PI * 2);
    ctx.stroke();
    // spokes
    ctx.lineWidth = 3;
    for (let i = 0; i < 10; i++) {
      const a = (i * Math.PI) / 5 + t * 0.15;
      ctx.strokeStyle = `rgba(${rgb}, 0.5)`;
      ctx.beginPath();
      ctx.moveTo(c + Math.cos(a) * 30, c + Math.sin(a) * 30);
      ctx.lineTo(c + Math.cos(a) * 48, c + Math.sin(a) * 48);
      ctx.stroke();
    }
    // core
    const g = ctx.createRadialGradient(c, c, 2, c, c, 30 + smooth * 10);
    g.addColorStop(0, 'rgba(235, 255, 248, 1)');
    g.addColorStop(0.45, `rgba(${rgb}, 0.9)`);
    g.addColorStop(1, `rgba(${rgb}, 0)`);
    ctx.fillStyle = g;
    ctx.beginPath();
    ctx.arc(c, c, 34 + smooth * 10, 0, Math.PI * 2);
    ctx.fill();
  }
  frame();
})();
