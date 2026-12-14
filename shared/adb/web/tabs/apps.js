import { $, content, empty, escapeHtml, icon, state } from '../runtime.js';

export function renderApps() {
    const rows = state.data || [];
    content.innerHTML = `<section class="card apps-card"><div class="apps-sticky"><div class="card-head"><div><h2>Installed apps</h2><div class="subtle" style="margin-top:5px">${rows.length} user apps</div></div><button class="button" data-refresh>${icon("e145")} Refresh</button></div><div class="toolbar"><input id="app-filter" class="input" placeholder="Filter package name" aria-label="Filter installed apps"></div></div>${rows.length ? `<div class="installed-app-list">${rows.map((a) => `<article class="app-row installed-app-row"><code class="installed-app-package" title="${escapeHtml(a.name)}">${escapeHtml(a.name)}</code><div class="installed-app-actions"><button class="button tonal" data-action="launch_app" data-value="${escapeHtml(a.name)}">Open</button><button class="button danger" data-action="stop_app" data-value="${escapeHtml(a.name)}">Force stop</button></div></article>`).join('')}</div>` : `<div class="installed-app-empty">${empty('No apps returned', 'Could not read the user app list.')}</div>`}</section>`;
    $('#app-filter').oninput = e => document.querySelectorAll('.app-row').forEach(r => r.hidden = !r.textContent.toLowerCase().includes(e.target.value.toLowerCase()));
  }
