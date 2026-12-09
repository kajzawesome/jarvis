const { ipcRenderer } = require('electron');
const path = require('path');
const collector = require('./collector.js');

// Icons arrive as data URLs (metrics.links[i].iconUrl) and launching runs in
// Rust (collector.launch(index)) - the widget no longer touches fs/spawn.
function iconMarkup(link) {
  if (link.iconUrl) {
    return `<img class="link-tile-icon-img" src="${link.iconUrl}" draggable="false" />`;
  }
  return `<div class="link-tile-icon">${(link.label || '?').slice(0, 1).toUpperCase()}</div>`;
}

async function refreshAndRerender(container) {
  const fresh = await collector.getLinks();
  render(container, fresh);
}

async function openAppPicker(container) {
  const panel = document.createElement('div');
  panel.className = 'app-picker';
  panel.innerHTML = `
    <input class="app-picker-search" type="text" placeholder="search detected apps..." />
    <div class="app-picker-list"><div class="node-empty">loading...</div></div>
    <button class="hud-btn app-picker-close">CANCEL</button>
  `;
  container.appendChild(panel);

  const searchInput = panel.querySelector('.app-picker-search');
  const listEl = panel.querySelector('.app-picker-list');
  searchInput.focus();

  panel.querySelector('.app-picker-close').addEventListener('click', () => panel.remove());

  let apps = [];
  try {
    apps = await collector.listInstalledApps();
  } catch (err) {
    listEl.innerHTML = `<div class="node-empty">could not list apps: ${err.message}</div>`;
    return;
  }

  function renderList(filter) {
    const q = filter.trim().toLowerCase();
    const matches = (q ? apps.filter((a) => a.name.toLowerCase().includes(q)) : apps).slice(0, 40);
    listEl.innerHTML =
      matches.map((a, i) => `<div class="app-picker-item" data-i="${i}">${a.name}</div>`).join('') ||
      '<div class="node-empty">no matches</div>';

    listEl.querySelectorAll('.app-picker-item').forEach((el) => {
      el.addEventListener('click', async () => {
        const app = matches[Number(el.dataset.i)];
        panel.remove();
        await collector.addLink({ label: app.name, type: 'app', target: app.target, args: app.args || null });
        await refreshAndRerender(container);
      });
    });
  }

  renderList('');
  searchInput.addEventListener('input', () => renderList(searchInput.value));
}

function render(container, data) {
  if (!data || data.state !== 'ok') {
    container.innerHTML = `<div class="node-empty">NO SIGNAL</div>`;
    return;
  }
  const links = data.metrics.links || [];

  container.innerHTML = `
    <div class="link-grid">
      ${links
        .map(
          (l, i) => `<div class="link-tile" data-index="${i}">
            <div class="link-tile-remove" data-remove="${i}" title="remove">&times;</div>
            ${iconMarkup(l)}
            <div class="link-tile-label">${l.label}</div>
          </div>`
        )
        .join('')}
      <div class="link-tile link-tile-add" data-add="app">
        <div class="link-tile-icon">+</div>
        <div class="link-tile-label">ADD APP</div>
      </div>
      <div class="link-tile link-tile-add" data-add="file">
        <div class="link-tile-icon">…</div>
        <div class="link-tile-label">BROWSE</div>
      </div>
      <div class="link-tile link-tile-add" data-add="url">
        <div class="link-tile-icon">U</div>
        <div class="link-tile-label">ADD URL</div>
      </div>
    </div>
  `;

  container.querySelectorAll('.link-tile[data-index]').forEach((el) => {
    el.addEventListener('click', () => {
      collector.launch(Number(el.dataset.index)).catch((err) => window.jarvisToast && window.jarvisToast('Launch failed', String(err)));
    });
  });

  container.querySelectorAll('.link-tile-remove').forEach((el) => {
    el.addEventListener('click', async (e) => {
      e.stopPropagation();
      await collector.removeLink(Number(el.dataset.remove));
      await refreshAndRerender(container);
    });
  });

  container.querySelector('[data-add="app"]').addEventListener('click', () => openAppPicker(container));

  container.querySelector('[data-add="file"]').addEventListener('click', async () => {
    const picked = await ipcRenderer.invoke('pick-path');
    if (!picked) return;
    const label = await window.jarvisPrompt('Label for this shortcut:', path.basename(picked));
    if (!label) return;
    const info = await window.Jarvis.invoke('path_info', { path: picked });
    const isDir = !!info.isDir;
    await collector.addLink({ label, type: isDir ? 'folder' : 'app', target: picked });
    await refreshAndRerender(container);
  });

  container.querySelector('[data-add="url"]').addEventListener('click', async () => {
    const url = await window.jarvisPrompt('URL (include https://):');
    if (!url) return;
    const label = await window.jarvisPrompt('Label:', url.replace(/^https?:\/\//, '').split('/')[0]);
    if (!label) return;
    await collector.addLink({ label, type: 'url', target: url });
    await refreshAndRerender(container);
  });
}

module.exports = { render };
