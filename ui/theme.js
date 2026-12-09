// Accent x light/dark theme engine, carried over from the Electron
// renderer (dashboard/renderer/app.js). Shared by every Jarvis window.
(function () {
  const ACCENTS = {
    green: '#00ff9c', blue: '#00c3ff', orange: '#ff8c00', purple: '#b877ff', red: '#ff5566',
    yellow: '#ffe600', pink: '#ff66c4', monochrome: '#e8e8e8', retro: '#4dff66',
  };
  const MODES = {
    dark: {
      bg: '#020403', bgPanel: 'rgba(4, 14, 9, 0.86)', bgPanelSolid: '#05130b', text: '#eafff2',
      mixTarget: '#000000', dimMix: 0.65, faintMix: 0.85,
      glow: (r, g, b) => `0 0 6px rgba(${r}, ${g}, ${b}, 0.55), 0 0 18px rgba(${r}, ${g}, ${b}, 0.15)`,
    },
    light: {
      bg: '#dbe3df', bgPanel: 'rgba(255, 255, 255, 0.92)', bgPanelSolid: '#f5f8f6', text: '#0f1f16',
      dimMixTarget: '#000000', dimMix: 0.5, faintMixTarget: '#ffffff', faintMix: 0.72,
      glow: (r, g, b) => `0 0 3px rgba(${r}, ${g}, ${b}, 0.8), 0 0 9px rgba(${r}, ${g}, ${b}, 0.35), 0 1px 3px rgba(0, 0, 0, 0.12)`,
    },
  };
  const hexToRgb = (h) => [1, 3, 5].map((i) => parseInt(h.replace('#', '').slice(i - 1, i + 1), 16));
  const rgbToHex = (c) => '#' + c.map((v) => Math.max(0, Math.min(255, Math.round(v))).toString(16).padStart(2, '0')).join('');
  const mix = (a, b, t) => {
    const [r1, g1, b1] = hexToRgb(a);
    const [r2, g2, b2] = hexToRgb(b);
    return rgbToHex([r1 + (r2 - r1) * t, g1 + (g2 - g1) * t, b1 + (b2 - b1) * t]);
  };
  function hue([r, g, b]) {
    r /= 255; g /= 255; b /= 255;
    const max = Math.max(r, g, b), min = Math.min(r, g, b), d = max - min;
    if (!d) return 0;
    let h = max === r ? ((g - b) / d) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
    h *= 60;
    return h < 0 ? h + 360 : h;
  }
  const GREEN_HUE = hue(hexToRgb(ACCENTS.green));

  function applyTheme(accentName, modeName) {
    const accent = ACCENTS[accentName] ? accentName : 'green';
    const m = MODES[modeName] || MODES.dark;
    const hex = ACCENTS[accent];
    const [r, g, b] = hexToRgb(hex);
    const s = document.documentElement.style;
    s.setProperty('--bg', m.bg);
    s.setProperty('--bg-panel', m.bgPanel);
    s.setProperty('--bg-panel-solid', m.bgPanelSolid);
    s.setProperty('--white', m.text);
    s.setProperty('--green', hex);
    s.setProperty('--green-dim', mix(hex, m.dimMixTarget || m.mixTarget, m.dimMix));
    s.setProperty('--green-faint', mix(hex, m.faintMixTarget || m.mixTarget, m.faintMix));
    s.setProperty('--green-rgb', `${r}, ${g}, ${b}`);
    s.setProperty('--glow', m.glow(r, g, b));
    s.setProperty('--icon-hue-rotate', `${accent === 'monochrome' ? 0 : hue([r, g, b]) - GREEN_HUE}deg`);
    s.setProperty('--icon-saturate', accent === 'monochrome' ? '0' : '1');
  }

  window.JarvisTheme = { ACCENTS, MODES: Object.keys(MODES), applyTheme };
})();
