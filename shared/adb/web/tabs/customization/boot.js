import { $, action, icon, toast } from '../../runtime.js';

export function bootPanel() {
      return `
        <div class="boot-modes-grid">
          <div class="boot-mode-card">
            <div class="boot-mode-top">
              <span class="icon" style="color:var(--accent); font-size:18px;">&#xe145;</span>
              <span class="boot-mode-title">System Reboot</span>
            </div>
            <p class="boot-mode-desc">Standard graceful restart of Android OS and running services.</p>
            <button class="boot-mode-btn system" data-reboot-target="system">${icon("e145")} Reboot System</button>
          </div>

          <div class="boot-mode-card">
            <div class="boot-mode-top">
              <span class="icon" style="color:#38bdf8; font-size:18px;">&#xe048;</span>
              <span class="boot-mode-title">Recovery Mode</span>
            </div>
            <p class="boot-mode-desc">Reboot to TWRP, OrangeFox, or Stock Recovery for flashing ROMs, wiping caches, or factory resets.</p>
            <button class="boot-mode-btn recovery" data-reboot-target="recovery">${icon("e048")} Boot Recovery</button>
          </div>

          <div class="boot-mode-card">
            <div class="boot-mode-top">
              <span class="icon" style="color:#fbbf24; font-size:18px;">&#xe0cc;</span>
              <span class="boot-mode-title">Bootloader / Fastboot</span>
            </div>
            <p class="boot-mode-desc">Enter low-level Fastboot mode for partition flashing (boot, recovery, vbmeta) and unlocking.</p>
            <button class="boot-mode-btn bootloader" data-reboot-target="bootloader">${icon("e0cc")} Bootloader (Fastboot)</button>
          </div>

          <div class="boot-mode-card">
            <div class="boot-mode-top">
              <span class="icon" style="color:#c084fc; font-size:18px;">&#xe14f;</span>
              <span class="boot-mode-title">Fastbootd (Dynamic Partitions)</span>
            </div>
            <p class="boot-mode-desc">Userspace fastboot mode on Android 10+ for resizing and flashing dynamic logical partitions.</p>
            <button class="boot-mode-btn fastbootd" data-reboot-target="fastboot">${icon("e14f")} Reboot Fastbootd</button>
          </div>

          <div class="boot-mode-card">
            <div class="boot-mode-top">
              <span class="icon" style="color:#f87171; font-size:18px;">&#xe000;</span>
              <span class="boot-mode-title">EDL Mode (Qualcomm 9008)</span>
            </div>
            <p class="boot-mode-desc">Emergency Download mode for unbricking and deep raw flashing on Qualcomm Snapdragon chipsets.</p>
            <button class="boot-mode-btn edl" data-reboot-target="edl">${icon("e000")} Reboot EDL (9008)</button>
          </div>

          <div class="boot-mode-card">
            <div class="boot-mode-top">
              <span class="icon" style="color:#60a5fa; font-size:18px;">&#xe0b9;</span>
              <span class="boot-mode-title">Sideload Mode</span>
            </div>
            <p class="boot-mode-desc">Directly enter Recovery ADB Sideload state for applying unsigned or signed firmware update zips.</p>
            <button class="boot-mode-btn sideload" data-reboot-target="sideload">${icon("e0b9")} Reboot Sideload</button>
          </div>

          <div class="boot-mode-card">
            <div class="boot-mode-top">
              <span class="icon" style="color:#fb923c; font-size:18px;">&#xe11b;</span>
              <span class="boot-mode-title">Safe Mode</span>
            </div>
            <p class="boot-mode-desc">Boots the system with all third-party applications suppressed to diagnose bootloops and crashes.</p>
            <button class="boot-mode-btn safemode" data-reboot-target="safemode">${icon("e11b")} Boot Safe Mode</button>
          </div>

          <div class="boot-mode-card">
            <div class="boot-mode-top">
              <span class="icon" style="color:#fca5a5; font-size:18px;">&#xe14c;</span>
              <span class="boot-mode-title">Power Off / Shutdown</span>
            </div>
            <p class="boot-mode-desc">Cleanly power down the Android device hardware without initiating a reboot sequence.</p>
            <button class="boot-mode-btn poweroff" id="power-off-btn">${icon("e14c")} Power Off Device</button>
          </div>
        </div>

        <section class="card" style="margin-top:16px;">
          <div class="card-head">
            <div>
              <h3>Hardware & Navigation Emulation</h3>
              <span class="subtle">Inject hardware button events over the ADB bridge</span>
            </div>
          </div>
          <div class="toolbar" style="margin-top:10px;">
            <button class="button" data-action="key_power">${icon("e14c")} Power / Wake</button>
            <button class="button" data-action="key_volume_up">${icon("e145")} Vol +</button>
            <button class="button" data-action="key_volume_down">${icon("e145")} Vol −</button>
            <button class="button tonal" data-action="key_home">${icon("e101")} Home</button>
            <button class="button tonal" data-action="key_back">${icon("e048")} Back</button>
            <button class="button tonal" data-action="key_recents">${icon("e14f")} Recents</button>
          </div>
        </section>
      `;
}

export function bindBoot() {
    document.querySelectorAll('[data-reboot-target]').forEach(btn => {
      btn.onclick = async () => {
        const target = btn.dataset.rebootTarget;
        if (confirm(`Reboot device into ${target.toUpperCase()} mode? The device may briefly disconnect.`)) {
          await action('reboot', target);
        }
      };
    });

    const powerOffBtn = $('#power-off-btn');
    if (powerOffBtn) {
      powerOffBtn.onclick = async () => {
        if (confirm('Power off the Android device hardware?')) {
          await action('shell', 'reboot -p');
          toast('Power off command sent.');
        }
      };
    }
}
