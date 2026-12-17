import { $, action, icon, toast } from '../../runtime.js';

export function backupPanel() {
      return `
        <div class="tool-grid">
          <div class="tool-panel">
            <div class="tool-panel-head">
              <span class="tool-panel-title">${icon("e0d7")} Full Device Backup (.ab)</span>
            </div>
            <p class="tool-panel-desc">Creates an Android backup archive (including installed APKs, shared media, and app configurations). The file will be placed in your PC Downloads folder.</p>
            <div class="notice" style="font-size:12px;">You will need to unlock your phone and tap "Back up my data" on the screen prompt to authorize the backup.</div>
            <button class="button primary" id="full-backup-btn" style="margin-top:4px;">${icon("e0cc")} Initiate Full Backup</button>
          </div>

          <div class="tool-panel">
            <div class="tool-panel-head">
              <span class="tool-panel-title">${icon("e14f")} Single Application Backup</span>
            </div>
            <p class="tool-panel-desc">Export a single application's APK and data to an encrypted or plain <code>.ab</code> file.</p>
            <div class="tool-action-row">
              <input id="backup-app-pkg" class="input mono" placeholder="Package name (e.g. com.whatsapp)">
              <button class="button tonal" id="backup-app-btn">Backup App</button>
            </div>
          </div>

          <div class="tool-panel">
            <div class="tool-panel-head">
              <span class="tool-panel-title">${icon("e048")} Live Partition Dumper (Root)</span>
            </div>
            <p class="tool-panel-desc">Extract raw flash block devices directly from <code>/dev/block/by-name/</code> into a pristine <code>.img</code> file on your computer.</p>
            <div class="preset-pills" style="margin-bottom:6px;">
              <span style="font-size:11px; color:#64748b; align-self:center;">Presets:</span>
              <button class="preset-pill" data-part-preset="boot">boot</button>
              <button class="preset-pill" data-part-preset="init_boot">init_boot</button>
              <button class="preset-pill" data-part-preset="recovery">recovery</button>
              <button class="preset-pill" data-part-preset="vbmeta">vbmeta</button>
              <button class="preset-pill" data-part-preset="vendor_boot">vendor_boot</button>
            </div>
            <div class="tool-action-row">
              <input id="dump-partition-name" class="input mono" placeholder="Partition name (e.g. boot)">
              <button class="button warning" id="dump-partition-btn">Dump to PC</button>
            </div>
          </div>

          <div class="tool-panel">
            <div class="tool-panel-head">
              <span class="tool-panel-title">${icon("e145")} Restore Android Backup</span>
            </div>
            <p class="tool-panel-desc">Restore an existing <code>.ab</code> archive back onto the connected Android device.</p>
            <div class="tool-action-row">
              <input id="restore-ab-path" class="input mono" placeholder="Select backup file (.ab)..." readonly>
              <button class="button tonal" id="browse-restore-ab-btn">Browse .ab</button>
            </div>
            <button class="button success" id="execute-restore-btn" style="margin-top:4px;">${icon("e145")} Restore to Device</button>
          </div>
        </div>
      `;
}

export function bindBackup() {
    const bugreportBtn = $('#gen-bugreport-btn');
    if (bugreportBtn) {
      bugreportBtn.onclick = async () => {
        toast('Generating comprehensive bugreport (this may take 20-30 seconds)...');
        try {
          const res = await action('bugreport');
          toast(res || 'Bugreport saved to Downloads folder!');
        } catch (err) { toast(String(err), true); }
      };
    }

    const fullBackupBtn = $('#full-backup-btn');
    if (fullBackupBtn) {
      fullBackupBtn.onclick = async () => {
        try {
          const res = await action('backup_full');
          toast(res || 'Backup started - check phone display!');
        } catch (err) { toast(String(err), true); }
      };
    }

    const backupAppBtn = $('#backup-app-btn');
    if (backupAppBtn) {
      backupAppBtn.onclick = async () => {
        const pkg = $('#backup-app-pkg').value.trim();
        if (!pkg) { toast('Enter a package name (e.g. com.example.app)', true); return; }
        try {
          const res = await action('backup_app', pkg);
          toast(res || 'App backup started!');
        } catch (err) { toast(String(err), true); }
      };
    }

    document.querySelectorAll('[data-part-preset]').forEach(btn => {
      btn.onclick = () => {
        const input = $('#dump-partition-name');
        if (input) { input.value = btn.dataset.partPreset; input.focus(); }
      };
    });

    const dumpPartBtn = $('#dump-partition-btn');
    if (dumpPartBtn) {
      dumpPartBtn.onclick = async () => {
        const part = $('#dump-partition-name').value.trim();
        if (!part) { toast('Enter or select a partition name to dump', true); return; }
        toast(`Dumping /dev/block/by-name/${part} to PC Downloads...`);
        try {
          const res = await action('dump_partition', part);
          toast(res || `Partition ${part} dumped successfully!`);
        } catch (err) { toast(String(err), true); }
      };
    }

    const browseRestoreBtn = $('#browse-restore-ab-btn');
    if (browseRestoreBtn) {
      browseRestoreBtn.onclick = async () => {
        try {
          const p = await action('pick_file', 'ab');
          if (p) $('#restore-ab-path').value = p;
        } catch {}
      };
    }

    const executeRestoreBtn = $('#execute-restore-btn');
    if (executeRestoreBtn) {
      executeRestoreBtn.onclick = async () => {
        const p = $('#restore-ab-path').value.trim();
        if (!p) { toast('Browse and select an .ab backup file first', true); return; }
        if (confirm(`Restore backup archive:\n${p}\n\nConfirm prompt on phone screen when prompted.`)) {
          try {
            const res = await action('restore_backup', p);
            toast(res || 'Restore command sent!');
          } catch (err) { toast(String(err), true); }
        }
      };
    }
}
