import { $, action, icon, state, toast } from '../../runtime.js';

export function firmwarePanel() {
      return `
        <div class="tool-grid">
          <div class="tool-panel" style="grid-column: 1 / -1;">
            <div class="tool-panel-head">
              <span class="tool-panel-title">${icon("e0cc")} Fastboot Device Bus</span>
              <button class="button tonal" id="scan-fastboot-btn">${icon("e145")} Scan Fastboot Devices</button>
            </div>
            <p class="tool-panel-desc">Check if any connected devices are running in Bootloader, Fastboot, or Fastbootd mode.</p>
            <div id="fastboot-scan-result" class="mono" style="padding:10px 14px; background:var(--well); border-radius:8px; font-size:12px; color:#38bdf8;">
              ${state.customFastbootDevices || 'Click "Scan Fastboot Devices" to query connected fastboot interfaces.'}
            </div>
          </div>

          <div class="tool-panel">
            <div class="tool-panel-head">
              <span class="tool-panel-title">${icon("e0cc")} Sideload OTA Firmware</span>
            </div>
            <p class="tool-panel-desc">Flash official or custom OTA update zip archives onto the device via <code>adb sideload update.zip</code>. The device must be in Recovery Sideload mode.</p>
            <div class="tool-action-row">
              <input id="ota-file-path" class="input mono" placeholder="Path to update.zip..." readonly>
              <button class="button tonal" id="browse-ota-btn">Browse .zip</button>
            </div>
            <button class="button primary" id="flash-ota-btn" style="margin-top:4px;">${icon("e145")} Begin OTA Sideload</button>
          </div>

          <div class="tool-panel">
            <div class="tool-panel-head">
              <span class="tool-panel-title">${icon("e14f")} Fastboot Partition Flasher</span>
            </div>
            <p class="tool-panel-desc">Flash kernel, ramdisk, recovery, or AVB meta partition images (<code>boot.img</code>, <code>recovery.img</code>, <code>vbmeta.img</code>) in fastboot mode.</p>
            <div style="display:flex; gap:8px;">
              <select id="fastboot-partition-select" class="input" style="width:140px;">
                <option value="boot">boot</option>
                <option value="init_boot">init_boot</option>
                <option value="recovery">recovery</option>
                <option value="vbmeta">vbmeta</option>
                <option value="vendor_boot">vendor_boot</option>
                <option value="dtbo">dtbo</option>
                <option value="system">system</option>
              </select>
              <input id="fastboot-img-path" class="input mono" placeholder="Path to image (.img)..." readonly>
              <button class="button tonal" id="browse-fastboot-img-btn">Browse</button>
            </div>
            <button class="button warning" id="flash-fastboot-btn" style="margin-top:4px;">${icon("e0cc")} Flash to Partition</button>
          </div>

          <div class="tool-panel" style="grid-column: 1 / -1;">
            <div class="tool-panel-head">
              <span class="tool-panel-title">${icon("e11b")} Diagnostic Bugreport Generator</span>
              <button class="button success" id="gen-bugreport-btn">${icon("e0cc")} Generate Bugreport ZIP</button>
            </div>
            <p class="tool-panel-desc">Produces a complete system state dump including kernel log ring buffer, tombstone crashes, ANR logs, package metadata, and dumpsys telemetry saved to your PC <code>~/Downloads/</code> directory.</p>
          </div>
        </div>
      `;
}

export function bindFirmware() {
    const scanFastbootBtn = $('#scan-fastboot-btn');
    if (scanFastbootBtn) {
      scanFastbootBtn.onclick = async () => {
        try {
          const res = await action('fastboot_devices');
          state.customFastbootDevices = res;
          const box = $('#fastboot-scan-result');
          if (box) box.textContent = res;
        } catch (err) { toast(String(err), true); }
      };
    }

    const browseOtaBtn = $('#browse-ota-btn');
    if (browseOtaBtn) {
      browseOtaBtn.onclick = async () => {
        try {
          const p = await action('pick_file', 'zip');
          if (p) $('#ota-file-path').value = p;
        } catch {}
      };
    }

    const flashOtaBtn = $('#flash-ota-btn');
    if (flashOtaBtn) {
      flashOtaBtn.onclick = async () => {
        const p = $('#ota-file-path').value.trim();
        if (!p) { toast('Please browse and select an OTA .zip file first.', true); return; }
        if (confirm(`Begin ADB sideload of:\n${p}\n\nEnsure device is in Recovery Sideload mode!`)) {
          toast('Starting OTA sideload, please wait...');
          try {
            const res = await action('sideload_ota', p);
            toast(res || 'OTA Sideload complete!');
          } catch (err) { toast(String(err), true); }
        }
      };
    }

    const browseFastbootImgBtn = $('#browse-fastboot-img-btn');
    if (browseFastbootImgBtn) {
      browseFastbootImgBtn.onclick = async () => {
        try {
          const p = await action('pick_file', 'img');
          if (p) $('#fastboot-img-path').value = p;
        } catch {}
      };
    }

    const flashFastbootBtn = $('#flash-fastboot-btn');
    if (flashFastbootBtn) {
      flashFastbootBtn.onclick = async () => {
        const part = $('#fastboot-partition-select').value;
        const img = $('#fastboot-img-path').value.trim();
        if (!img) { toast('Please select an image file (.img) to flash.', true); return; }
        if (confirm(`Flash image:\n${img}\n\nTo partition [${part}] in fastboot mode?`)) {
          toast(`Flashing ${part}...`);
          try {
            const res = await action('fastboot_flash', part, img);
            toast(res || `Fastboot flash to ${part} finished!`);
          } catch (err) { toast(String(err), true); }
        }
      };
    }
}
