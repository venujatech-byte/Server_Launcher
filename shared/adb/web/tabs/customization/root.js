import { $, action, escapeHtml, icon, state, toast } from '../../runtime.js';

export function rootPanel(t) {
      const rootStatus = state.customRootStatus;
      const isRooted = rootStatus ? rootStatus.includes('ROOTED') : t.is_rooted;

      return `
        <div class="root-banner">
          <div>
            <div style="display:flex; align-items:center; gap:10px;">
              <span class="root-status-pill ${isRooted ? 'rooted' : 'unrooted'}">
                ● ${isRooted ? 'DEVICE ROOTED (UID 0)' : 'STOCK / UNROOTED'}
              </span>
              <span class="chip mono">SELinux: ${escapeHtml(t.selinux || 'Enforcing')}</span>
            </div>
            <div style="margin-top:6px; color:#cbd5e1; font-size:13px;">
              ${rootStatus ? escapeHtml(rootStatus) : 'Click "Run Root Verification" to detect active su binary, Magisk, KernelSU, or APatch modules.'}
            </div>
          </div>
          <button class="button primary" id="run-root-check-btn">${icon("e145")} Run Root Verification</button>
        </div>

        <div class="tool-grid" style="margin-top:16px;">
          <div class="tool-panel">
            <div class="tool-panel-head">
              <span class="tool-panel-title">${icon("e048")} SELinux Runtime State</span>
              <span class="chip mono" id="selinux-live-chip">${escapeHtml(t.selinux || 'Enforcing')}</span>
            </div>
            <p class="tool-panel-desc">Switch SELinux enforcement without restarting. Permissive mode logs AVC denials without blocking root operations or system modifications.</p>
            <div class="tool-action-row">
              <button class="button tonal" id="selinux-permissive-btn">Set Permissive (0)</button>
              <button class="button" id="selinux-enforcing-btn">Set Enforcing (1)</button>
            </div>
          </div>

          <div class="tool-panel">
            <div class="tool-panel-head">
              <span class="tool-panel-title">${icon("e0d7")} Partition Remount (RW)</span>
            </div>
            <p class="tool-panel-desc">Remount Android <code>/system</code>, <code>/vendor</code>, and <code>/product</code> partitions as Read-Write to allow replacing system files, fonts, or boot animations.</p>
            <div class="tool-action-row">
              <button class="button warning" id="remount-system-btn">${icon("e0cc")} Remount /system as RW</button>
            </div>
          </div>

          <div class="tool-panel" style="grid-column: 1 / -1;">
            <div class="tool-panel-head">
              <span class="tool-panel-title">${icon("e14f")} Superuser Root Shell (su -c)</span>
              <span class="subtle mono">uid=0(root) gid=0(root)</span>
            </div>
            <p class="tool-panel-desc">Execute privileged commands with superuser credentials. Output is captured below.</p>
            <div class="preset-pills" style="margin-bottom:8px;">
              <span style="font-size:11px; color:#64748b; align-self:center;">Quick Commands:</span>
              <button class="preset-pill" data-su-preset="id">id</button>
              <button class="preset-pill" data-su-preset="magisk -v">magisk -v</button>
              <button class="preset-pill" data-su-preset="ls -la /data/adb">ls -la /data/adb</button>
              <button class="preset-pill" data-su-preset="mount | grep system">grep system mount</button>
              <button class="preset-pill" data-su-preset="dmesg | tail -n 25">kernel dmesg</button>
            </div>
            <form id="su-shell-form" class="tool-action-row">
              <input id="su-shell-input" class="input mono" placeholder="su -c id" autocomplete="off">
              <button class="button primary">Run Root Command</button>
            </form>
            <pre id="su-shell-output" class="console" style="min-height:160px; margin-top:8px;">Ready for root shell execution.</pre>
          </div>
        </div>
      `;
}

export function bindRoot(renderFirmware) {
    const runRootCheckBtn = $('#run-root-check-btn');
    if (runRootCheckBtn) {
      runRootCheckBtn.onclick = async () => {
        toast('Checking root status and superuser binaries...');
        try {
          const res = await action('root_check');
          state.customRootStatus = res;
          renderFirmware();
        } catch (err) {
          toast(String(err), true);
        }
      };
    }

    const selinuxPermBtn = $('#selinux-permissive-btn');
    if (selinuxPermBtn) {
      selinuxPermBtn.onclick = async () => {
        try {
          await action('set_selinux', '0');
          const chip = $('#selinux-live-chip');
          if (chip) chip.textContent = 'Permissive';
        } catch (e) { toast(String(e), true); }
      };
    }

    const selinuxEnfBtn = $('#selinux-enforcing-btn');
    if (selinuxEnfBtn) {
      selinuxEnfBtn.onclick = async () => {
        try {
          await action('set_selinux', '1');
          const chip = $('#selinux-live-chip');
          if (chip) chip.textContent = 'Enforcing';
        } catch (e) { toast(String(e), true); }
      };
    }

    const remountBtn = $('#remount-system-btn');
    if (remountBtn) {
      remountBtn.onclick = async () => {
        try {
          const res = await action('remount_system');
          toast(res || 'Remount command completed');
        } catch (e) { toast(String(e), true); }
      };
    }

    document.querySelectorAll('[data-su-preset]').forEach(btn => {
      btn.onclick = () => {
        const input = $('#su-shell-input');
        if (input) { input.value = btn.dataset.suPreset; input.focus(); }
      };
    });

    const suForm = $('#su-shell-form');
    if (suForm) {
      suForm.onsubmit = async (e) => {
        e.preventDefault();
        const cmd = $('#su-shell-input').value.trim();
        if (!cmd) return;
        const out = $('#su-shell-output');
        out.textContent = `# su -c "${cmd}"\nExecuting with UID 0...`;
        try {
          const res = await action('shell', `su -c "${cmd}"`);
          out.textContent = `# su -c "${cmd}"\n${res || '(no output / completed)'}`;
        } catch (err) {
          out.textContent = `# su -c "${cmd}"\nError: ${err}`;
        }
      };
    }
}
