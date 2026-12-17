import { escapeHtml, state } from '../../runtime.js';

export function prepareTopApps({ processes, s, memUsage }) {
    // ══════════════════════════════════════════════════════════════════════════
    // WINDOWS TASK MANAGER: Authentic Two-Tier Header Process Grid
    // ══════════════════════════════════════════════════════════════════════════
    function isForegroundApp(nameLower) {
      if (
        nameLower.startsWith('[') || nameLower.startsWith('kworker') ||
        nameLower.startsWith('irq/') || nameLower.startsWith('ksoftirqd') ||
        nameLower.startsWith('rcu_') || nameLower.startsWith('migration') ||
        nameLower.startsWith('kswapd') || nameLower.startsWith('jbd2') ||
        nameLower.startsWith('cpuhp') || nameLower.startsWith('khugepaged') ||
        nameLower.startsWith('kcompactd') || nameLower.startsWith('kdevtmpfs') ||
        nameLower.startsWith('kauditd') || nameLower.startsWith('threadpool') ||
        nameLower.startsWith('dedicatedworker') || nameLower.startsWith('chrome_') ||
        nameLower.startsWith('perfetto') || nameLower.startsWith('compositor') ||
        nameLower.startsWith('js helper') || nameLower.startsWith('v8 ') ||
        nameLower.startsWith('crashpad') || nameLower.startsWith('sandbox') ||
        nameLower.startsWith('gmain') || nameLower.startsWith('gdbus')
      ) {
        return false;
      }
      const bgKeywords = [
        'systemd', 'dbus', 'polkit', 'accounts-daemon', 'upower', 'udevd', 'cron', 'crond',
        'syslog', 'rsyslog', 'networkmanager', 'wpa_supplicant', 'bluetoothd', 'cupsd',
        'avahi-daemon', 'colord', 'boltd', 'thermald', 'auditd', 'atd', 'smartd', 'gdm',
        'lightdm', 'sddm', 'pipewire', 'wireplumber', 'pulseaudio', 'rtkit-daemon',
        'packagekitd', 'kerneloops', 'whoopsie', 'unattended-upgr', 'snapd', 'containerd',
        'dockerd', 'libvirtd', 'libinput-debug', 'systemd-oomd', 'systemd-resolved',
        'systemd-journald', 'systemd-logind', 'systemd-udevd', 'systemd-timesyncd',
        'irqbalance', 'acpid', 'mcelog', 'gssproxy', 'rpcbind', 'sshd', 'adbd', 'logd',
        'servicemanager', 'hwservicemanager', 'vold', 'netd', 'installd', 'keystore'
      ];
      return !bgKeywords.some(kw => nameLower.includes(kw));
    }

    function getAppBaseName(rawName) {
      let clean = String(rawName || 'Unknown').trim();
      if (clean.includes('/')) clean = clean.split('/').pop();
      if (clean.includes(' (sub-')) clean = clean.split(' (sub-')[0];
      if (clean.includes(':')) clean = clean.split(':')[0];
      if (clean.includes(' ')) clean = clean.split(' ')[0];
      return clean || rawName;
    }

    function formatTmCpu(cpu) {
      if (cpu < 0.05) return '0%';
      if (cpu < 10.0) return cpu.toFixed(1) + '%';
      return Math.round(cpu) + '%';
    }

    function getTmCpuHeat(cpu) {
      if (cpu < 0.1) return 'heat-0';
      if (cpu < 2.0) return 'heat-1';
      if (cpu < 10.0) return 'heat-2';
      if (cpu < 25.0) return 'heat-3';
      return 'heat-4';
    }

    function formatTmMem(bytes) {
      if (bytes < 1024 * 1024 * 1024) {
        return (bytes / (1024 * 1024)).toFixed(1) + ' MB';
      }
      return (bytes / (1024 * 1024 * 1024)).toFixed(1) + ' GB';
    }

    function getTmMemHeat(bytes) {
      if (bytes < 50 * 1024 * 1024) return 'heat-0';
      if (bytes < 250 * 1024 * 1024) return 'heat-1';
      if (bytes < 700 * 1024 * 1024) return 'heat-2';
      if (bytes < 1800 * 1024 * 1024) return 'heat-3';
      return 'heat-4';
    }

    function formatTmDisk(rate) {
      if (rate == null || !Number.isFinite(rate)) return '—';
      if (rate < 1024) return Math.round(rate) + ' B/s';
      if (rate < 1024 * 1024) return (rate / 1024).toFixed(1) + ' KB/s';
      return (rate / (1024 * 1024)).toFixed(1) + ' MB/s';
    }

    function formatTmNetworkBytes(bytes) {
      if (bytes == null || !Number.isFinite(bytes)) return '—';
      if (bytes < 1024) return `${bytes} B`;
      if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
      if (bytes < 1024 ** 3) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
      return `${(bytes / (1024 ** 3)).toFixed(1)} GB`;
    }

    function formatTmGpuMemory(bytes) {
      if (bytes == null || !Number.isFinite(bytes)) return '—';
      if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`;
      return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
    }

    function getTmGpuHeat(bytes) {
      if (bytes < 16 * 1024 * 1024) return 'heat-0';
      if (bytes < 64 * 1024 * 1024) return 'heat-1';
      if (bytes < 256 * 1024 * 1024) return 'heat-2';
      return 'heat-3';
    }

    // Only device-reported processes may be selected or terminated.
    const rawProcList = processes || [];
    const expandedRawList = rawProcList.map(p => ({
      pid: p.pid,
      name: p.name,
      cpu: Number(p.cpu_usage ?? p.cpu_pct ?? p.cpu ?? 0),
      mem: Number(p.memory_bytes ?? ((p.memory_kb ?? p.memory ?? 0) * 1024)),
      disk: p.disk_rate_bps == null ? null : Number(p.disk_rate_bps),
      networkBytes: p.network_bytes == null ? null : Number(p.network_bytes),
      gpuMemoryBytes: p.gpu_memory_bytes == null ? null : Number(p.gpu_memory_bytes),
      uid: p.uid == null ? null : Number(p.uid),
      status: p.status || 'running'
    }));

    const groupsMap = new Map();
    for (const p of expandedRawList) {
      const baseName = getAppBaseName(p.name);
      const key = baseName.toLowerCase();
      if (!groupsMap.has(key)) {
        groupsMap.set(key, {
          key,
          displayName: baseName,
          isApp: isForegroundApp(key),
          children: []
        });
      }
      groupsMap.get(key).children.push(p);
    }

    const normFactor = Math.max(1, s.cpu_cores || 8);
    const totalSystemCpu = Number(s.cpu_usage_pct ?? state.sensorHistory.at(-1)?.cpu ?? 0);
    const sysWatts = Number(s.power_watts ?? 0);

    const allGroups = [];
    for (const grp of groupsMap.values()) {
      grp.children.sort((a, b) => b.cpu - a.cpu || b.mem - a.mem || a.pid - b.pid);
      const sumCpu = grp.children.reduce((acc, c) => acc + c.cpu, 0);
      const sumMem = grp.children.reduce((acc, c) => acc + c.mem, 0);
      const sumDiskRate = grp.children.reduce((acc, c) => acc + (c.disk || 0), 0);
      const diskAvailable = grp.children.some(c => c.disk != null);
      const networkByUid = new Map(grp.children.filter(c => c.uid != null && c.networkBytes != null).map(c => [c.uid, c.networkBytes]));
      const sumNetworkBytes = networkByUid.size ? [...networkByUid.values()].reduce((sum, bytes) => sum + bytes, 0) : null;
      const gpuAvailable = grp.children.some(c => c.gpuMemoryBytes != null);
      const sumGpuMemory = gpuAvailable ? grp.children.reduce((sum, c) => sum + (c.gpuMemoryBytes || 0), 0) : null;
      const pids = grp.children.map(c => c.pid);
      const normCpu = sumCpu / normFactor;

      const groupCpuFrac = Math.min(1, Math.max(0, normCpu / 100));
      const sumPowerWatts = (sysWatts * 0.75 * groupCpuFrac)
        + Math.min(2, sumDiskRate / 100000000);

      let powerRating = 'Very low';
      if (sumPowerWatts >= 15.0 || normCpu >= 32.0) {
        powerRating = 'Very high';
      } else if (sumPowerWatts >= 7.0 || normCpu >= 16.0) {
        powerRating = 'High';
      } else if (sumPowerWatts >= 2.5 || normCpu >= 6.0) {
        powerRating = 'Moderate';
      } else if (sumPowerWatts >= 0.8 || normCpu >= 1.0) {
        powerRating = 'Low';
      }

      allGroups.push({
        ...grp,
        sumCpu,
        normCpu,
        sumMem,
        sumDiskRate,
        diskAvailable,
        sumNetworkBytes,
        sumGpuMemory,
        sumPowerWatts,
        powerRating,
        pids
      });
    }

    const searchQ = (state.topAppsSearch || state.sensorFilter || '').trim().toLowerCase();
    const filteredGroups = searchQ ? allGroups.filter(g =>
      g.displayName.toLowerCase().includes(searchQ) ||
      g.pids.some(p => String(p).includes(searchQ))
    ) : allGroups;

    const sortCol = state.topAppsSort || 'mem';
    const sortDesc = state.topAppsSortDesc !== false;

    filteredGroups.sort((a, b) => {
      let res = 0;
      if (sortCol === 'name') {
        res = a.displayName.localeCompare(b.displayName);
      } else if (sortCol === 'cpu') {
        res = a.sumCpu - b.sumCpu;
      } else if (sortCol === 'mem') {
        res = a.sumMem - b.sumMem;
      } else if (sortCol === 'disk') {
        res = a.sumDiskRate - b.sumDiskRate;
      } else if (sortCol === 'net') {
        res = (a.sumNetworkBytes || 0) - (b.sumNetworkBytes || 0);
      } else if (sortCol === 'gpu') {
        res = (a.sumGpuMemory || 0) - (b.sumGpuMemory || 0);
      } else if (sortCol === 'power') {
        res = a.sumPowerWatts - b.sumPowerWatts;
      }
      return sortDesc ? -res : res;
    });

    const appsGroups = filteredGroups.filter(g => g.isApp);
    const bgGroups = filteredGroups.filter(g => !g.isApp);

    const headerCpu = s.cpu_usage_pct != null || state.sensorHistory.length ? Math.round(totalSystemCpu) + '%' : '—';
    const headerMem = memUsage != null ? Math.round(memUsage) + '%' : '—';
    const headerDisk = '—';
    const headerNet = '—';
    const gpuGroups = allGroups.filter(group => group.sumGpuMemory != null);
    const headerGpu = gpuGroups.length
      ? formatTmGpuMemory(gpuGroups.reduce((sum, group) => sum + group.sumGpuMemory, 0))
      : '—';
    const headerPower = s.power_watts != null ? `${sysWatts} W` : '—';

    function renderGroupRow(grp) {
      const isMulti = grp.children.length > 1;
      const isExpanded = state.topAppsExpandedGroups instanceof Set ? state.topAppsExpandedGroups.has(grp.key) : false;
      const isSelected = state.topAppsSelectedPid === grp.pids[0] || (!isExpanded && grp.pids.includes(state.topAppsSelectedPid));

      const cpuHeat = getTmCpuHeat(grp.normCpu);
      const memHeat = getTmMemHeat(grp.sumMem);
      const gpuHeat = getTmGpuHeat(grp.sumGpuMemory || 0);

      let pwrHtml = '';
      if (grp.powerRating === 'Very low') {
        pwrHtml = `<span class="tm-pwr-very-low">Very low</span>`;
      } else if (grp.powerRating === 'Low') {
        pwrHtml = `<span class="tm-pwr-pill tm-pwr-low">Low</span>`;
      } else if (grp.powerRating === 'Moderate') {
        pwrHtml = `<span class="tm-pwr-pill tm-pwr-moderate">Moderate</span>`;
      } else if (grp.powerRating === 'High') {
        pwrHtml = `<span class="tm-pwr-pill tm-pwr-high">High</span>`;
      } else {
        pwrHtml = `<span class="tm-pwr-pill tm-pwr-very-high">Very high</span>`;
      }

      let rowsHtml = `
        <div class="tm-row ${isSelected ? 'selected' : ''}" data-pid="${grp.pids[0]}" data-key="${escapeHtml(grp.key)}">
          <div class="tm-cell col-name">
            ${isMulti ? `
              <button class="tm-expander-btn" data-toggle-group="${escapeHtml(grp.key)}" title="${isExpanded ? 'Collapse' : 'Expand'} subprocesses">
                <span class="tm-chevron ${isExpanded ? 'expanded' : ''}">›</span>
              </button>
            ` : `<span class="tm-expander-spacer"></span>`}
            <svg class="tm-app-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
              <rect x="2" y="3" width="20" height="14" rx="2"></rect>
              <line x1="8" y1="21" x2="16" y2="21"></line>
              <line x1="12" y1="17" x2="12" y2="21"></line>
            </svg>
            <span class="tm-app-name" title="${escapeHtml(grp.displayName)}">${escapeHtml(grp.displayName)}${isMulti ? ` (${grp.children.length})` : ''}</span>
          </div>
          <div class="tm-cell col-metric">
            <span class="tm-heat-block ${cpuHeat}">${formatTmCpu(grp.normCpu)}</span>
          </div>
          <div class="tm-cell col-metric">
            <span class="tm-heat-block ${memHeat}">${formatTmMem(grp.sumMem)}</span>
          </div>
          <div class="tm-cell col-metric">
            <span class="tm-heat-block heat-0">${formatTmDisk(grp.diskAvailable ? grp.sumDiskRate : null)}</span>
          </div>
          <div class="tm-cell col-metric">
            <span class="tm-heat-block heat-0">${formatTmNetworkBytes(grp.sumNetworkBytes)}</span>
          </div>
          <div class="tm-cell col-metric">
            <span class="tm-heat-block ${gpuHeat}">${formatTmGpuMemory(grp.sumGpuMemory)}</span>
          </div>
          <div class="tm-cell col-metric">
            <div class="tm-pwr-cell">${pwrHtml}</div>
          </div>
        </div>
      `;

      if (isMulti && isExpanded) {
        for (const child of grp.children) {
          const childNormCpu = child.cpu / normFactor;
          const isChildSel = state.topAppsSelectedPid === child.pid;
          rowsHtml += `
            <div class="tm-row tm-child-row ${isChildSel ? 'selected' : ''}" data-pid="${child.pid}">
              <div class="tm-cell col-name">
                <span class="tm-child-pid">PID ${child.pid}</span>
                <span class="tm-app-name">${escapeHtml(child.name)}</span>
              </div>
              <div class="tm-cell col-metric">
                <span class="tm-heat-block heat-0">${formatTmCpu(childNormCpu)}</span>
              </div>
              <div class="tm-cell col-metric">
                <span class="tm-heat-block heat-0">${formatTmMem(child.mem)}</span>
              </div>
              <div class="tm-cell col-metric">
                <span class="tm-heat-block heat-0">${formatTmDisk(child.disk)}</span>
              </div>
              <div class="tm-cell col-metric">
                <span class="tm-heat-block heat-0" title="Network usage is tracked by Android per app UID">—</span>
              </div>
              <div class="tm-cell col-metric">
                <span class="tm-heat-block heat-0">${formatTmGpuMemory(child.gpuMemoryBytes)}</span>
              </div>
              <div class="tm-cell col-metric">
                <div class="tm-pwr-cell"><span class="tm-pwr-very-low">Very low</span></div>
              </div>
            </div>
          `;
        }
      }

      return rowsHtml;
    }

    const topAppsTable = () => `
      <section class="tm-card">
        <div class="tm-toolbar">
          <div class="tm-toolbar-left">
            <span class="tm-title">Processes</span>
            <span class="tm-count-pill">${expandedRawList.length} processes</span>
          </div>
          <div class="tm-toolbar-right">
            <div class="tm-actions-row">
              <select class="tm-interval-select" id="tm-refresh-cadence" aria-label="Refresh interval">
                <option value="1000" ${state.sensorsCadence === 1000 ? 'selected' : ''}>⏱ 1s (High)</option>
                <option value="2000" ${state.sensorsCadence === 2000 ? 'selected' : ''}>⏱ 2s (Fast)</option>
                <option value="5000" ${state.sensorsCadence === 5000 ? 'selected' : ''}>⏱ 5s (Default)</option>
                <option value="10000" ${state.sensorsCadence === 10000 ? 'selected' : ''}>⏱ 10s (Low)</option>
                <option value="0" ${state.sensorsCadence === 0 ? 'selected' : ''}>⏱ Paused</option>
              </select>
            </div>
            <div class="tm-search-wrap">
              <svg class="tm-search-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                <circle cx="11" cy="11" r="8"></circle>
                <line x1="21" y1="21" x2="16.65" y2="16.65"></line>
              </svg>
              <input class="tm-search-input" id="sensor-app-filter" aria-label="Search processes by name or PID" value="${escapeHtml(state.topAppsSearch || state.sensorFilter || '')}" placeholder="Search by name or PID...">
              ${(state.topAppsSearch || state.sensorFilter) ? `<button class="tm-search-clear" id="sensor-app-filter-clear">✕</button>` : ''}
            </div>
              <button class="tm-end-task-btn ${state.topAppsSelectedPid ? 'active' : 'disabled'}" id="tm-btn-end-task" ${!state.topAppsSelectedPid ? 'disabled' : ''}>
                ✕ ${state.topAppsSelectedPid ? `End task (PID ${state.topAppsSelectedPid})` : 'End task'}
              </button>
          </div>
        </div>

        <div class="tm-table-wrap">
          <div class="tm-grid">
            <!-- Two-tier Stacked Headers -->
            <div class="tm-header-row">
              <div class="tm-header-cell col-name ${sortCol === 'name' ? 'sorted' : ''}" data-sort="name">
                <div class="tm-header-bottom-label">Name <span class="tm-sort-arrow">${sortCol === 'name' ? (sortDesc ? '↓' : '↑') : ''}</span></div>
              </div>
              <div class="tm-header-cell col-metric ${sortCol === 'cpu' ? 'sorted' : ''}" data-sort="cpu">
                <div class="tm-header-top-val">${headerCpu}</div>
                <div class="tm-header-bottom-label">CPU <span class="tm-sort-arrow">${sortCol === 'cpu' ? (sortDesc ? '↓' : '↑') : ''}</span></div>
              </div>
              <div class="tm-header-cell col-metric ${sortCol === 'mem' ? 'sorted' : ''}" data-sort="mem">
                <div class="tm-header-top-val">${headerMem}</div>
                <div class="tm-header-bottom-label">Memory <span class="tm-sort-arrow">${sortCol === 'mem' ? (sortDesc ? '↓' : '↑') : ''}</span></div>
              </div>
              <div class="tm-header-cell col-metric ${sortCol === 'disk' ? 'sorted' : ''}" data-sort="disk">
                <div class="tm-header-top-val">${headerDisk}</div>
                <div class="tm-header-bottom-label">Disk <span class="tm-sort-arrow">${sortCol === 'disk' ? (sortDesc ? '↓' : '↑') : ''}</span></div>
              </div>
              <div class="tm-header-cell col-metric ${sortCol === 'net' ? 'sorted' : ''}" data-sort="net">
                <div class="tm-header-top-val">${headerNet}</div>
                <div class="tm-header-bottom-label">Data used <span class="tm-sort-arrow">${sortCol === 'net' ? (sortDesc ? '↓' : '↑') : ''}</span></div>
              </div>
              <div class="tm-header-cell col-metric ${sortCol === 'gpu' ? 'sorted' : ''}" data-sort="gpu">
                <div class="tm-header-top-val">${headerGpu}</div>
                <div class="tm-header-bottom-label">GPU mem <span class="tm-sort-arrow">${sortCol === 'gpu' ? (sortDesc ? '↓' : '↑') : ''}</span></div>
              </div>
              <div class="tm-header-cell col-metric ${sortCol === 'power' ? 'sorted' : ''}" data-sort="power">
                <div class="tm-header-top-val">${headerPower}</div>
                <div class="tm-header-bottom-label">Power <span class="tm-sort-arrow">${sortCol === 'power' ? (sortDesc ? '↓' : '↑') : ''}</span></div>
              </div>
            </div>

            <!-- Section 1: Apps -->
            ${appsGroups.length ? `
              <div class="tm-section-row" data-toggle-section="apps">
                <span class="tm-section-chevron ${state.topAppsAppsExpanded !== false ? 'expanded' : ''}">›</span>
                <span>Apps (${appsGroups.length})</span>
              </div>
              ${state.topAppsAppsExpanded !== false ? appsGroups.map(renderGroupRow).join('') : ''}
            ` : ''}

            <!-- Section 2: Background processes -->
            ${bgGroups.length ? `
              <div class="tm-section-row" data-toggle-section="bg">
                <span class="tm-section-chevron ${state.topAppsBgExpanded ? 'expanded' : ''}">›</span>
                <span>Background processes (${bgGroups.length})</span>
              </div>
              ${state.topAppsBgExpanded ? bgGroups.map(renderGroupRow).join('') : ''}
            ` : ''}

            ${(!appsGroups.length && !bgGroups.length) ? `
              <div style="grid-column: 1 / -1; padding: 36px 0; text-align: center; color: #94a3b8;">
                ${rawProcList.length ? 'No processes match the search query.' : 'No process data available from this device.'}
              </div>
            ` : ''}
          </div>
        </div>
      </section>
    `;
    return { allGroups, topAppsTable };
}
