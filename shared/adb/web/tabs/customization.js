import { content, icon, state } from '../runtime.js';
import { bindBoot, bootPanel } from './customization/boot.js';
import { bindRoot, rootPanel } from './customization/root.js';
import { bindFirmware, firmwarePanel } from './customization/firmware.js';
import { backupPanel, bindBackup } from './customization/backup.js';
import { bindTweaks, tweaksPanel } from './customization/tweaks.js';

export async function renderFirmware() {
    const subtab = state.customSubtab || 'boot';
    const t = state.telemetry || {};

    let subtabHtml = '';

    if (subtab === 'boot') {
      subtabHtml = bootPanel();
    } else if (subtab === 'root') {
      subtabHtml = rootPanel(t);
    } else if (subtab === 'firmware') {
      subtabHtml = firmwarePanel();
    } else if (subtab === 'backup') {
      subtabHtml = backupPanel();
    } else if (subtab === 'tweaks') {
      subtabHtml = tweaksPanel(t);
    }

    content.innerHTML = `
      <div class="custom-suite">
        <nav class="custom-subnav">
          <button class="custom-subtab-btn ${subtab === 'boot' ? 'active' : ''}" data-custom-tab="boot">${icon("e145")} Power & Boot Modes</button>
          <button class="custom-subtab-btn ${subtab === 'root' ? 'active' : ''}" data-custom-tab="root">${icon("e048")} Root & Superuser</button>
          <button class="custom-subtab-btn ${subtab === 'firmware' ? 'active' : ''}" data-custom-tab="firmware">${icon("e0cc")} Firmware & Fastboot</button>
          <button class="custom-subtab-btn ${subtab === 'backup' ? 'active' : ''}" data-custom-tab="backup">${icon("e0d7")} Backup & Restore</button>
          <button class="custom-subtab-btn ${subtab === 'tweaks' ? 'active' : ''}" data-custom-tab="tweaks">${icon("e14f")} System Tweaks</button>
        </nav>
        ${subtabHtml}
      </div>
    `;

    document.querySelectorAll('[data-custom-tab]').forEach(btn => {
      btn.onclick = () => {
        state.customSubtab = btn.dataset.customTab;
        renderFirmware();
      };
    });

    bindBoot();
    bindRoot(renderFirmware);
    bindFirmware();
    bindBackup();
    bindTweaks(renderFirmware);
  }
