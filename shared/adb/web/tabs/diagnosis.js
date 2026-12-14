import {
    $, action, content, escapeHtml, icon, invokeOrFail, loadData, state, toast,
    updateHeaderTelemetryControls,
} from '../runtime.js';
import { prepareTopApps } from './diagnosis/top-apps.js';
import { renderOverviewView } from './diagnosis/overview.js';
import { renderCpuView } from './diagnosis/cpu.js';
import { renderRamView } from './diagnosis/ram.js';
import { renderGpuView } from './diagnosis/gpu.js';
import { renderStorageView } from './diagnosis/storage.js';
import { renderWifiView } from './diagnosis/wifi.js';
import { renderCellularView } from './diagnosis/cellular.js';
import { renderDataUsageView } from './diagnosis/data-usage.js';
import { renderPowerView } from './diagnosis/power.js';
import { renderBluetoothView } from './diagnosis/bluetooth.js';
import { renderTemperatureView } from './diagnosis/temperature.js';
import { renderHardwareSensors } from './hardware-sensors.js';

export async function pollSensors(force = false) {
    if (state.sensorBusy || state.tab !== 'sensors' || (!force && (document.hidden || state.sensorsCadence === 0))) return;
    state.sensorBusy = true;
    try {
      await loadData('sensors');
      if (state.tab === 'sensors' && !document.activeElement?.matches('#sensor-app-filter')) {
        renderSensors();
      }
    } finally {
      state.sensorBusy = false;
      if (state.tab === 'sensors' && state.sensorsCadence > 0 && !document.hidden) {
        clearTimeout(state.sensorTimer);
        state.sensorTimer = setTimeout(pollSensors, state.sensorsCadence);
      }
    }
  }

export function renderSensors() {
    const s = state.data || {}, t = state.telemetry || {};
    const subtabs = [
      ['overview', 'Overview', 'e038'],
      ['top-apps', 'Top Apps', 'e129'],
      ['cpu', 'CPU', 'e0a9'],
      ['ram', 'RAM', 'e445'],
      ['gpu', 'GPU', 'e0df'],
      ['storage', 'Storage', 'e0c5'],
      ['wifi', 'Wi-Fi', 'e1ae'],
      ['cellular', 'Cellular', 'e142'],
      ['data-usage', 'Data Usage', 'e125'],
      ['power', 'Power', 'e055'],
      ['bluetooth', 'Bluetooth', 'e05c'],
      ['temperature', 'Temperature', 'e186']
    ];

    const kb = (value) => {
      if (value == null || !Number.isFinite(Number(value))) return 'Unavailable';
      return `${(Number(value) / 1024 / 1024).toFixed(2)} GB`;
    };
    const onOff = (value) => value == null ? 'Unavailable' : value ? 'On' : 'Off';
    const avg = (arr) => arr.length ? arr.reduce((a, b) => a + b, 0) / arr.length : 0;
    const peak = (arr) => arr.length ? Math.max(...arr) : 0;

    const currentCpu = Number(s.cpu_usage_pct ?? state.sensorHistory.at(-1)?.cpu ?? 0);
    const memUsage = s.mem_total_kb && s.mem_available_kb != null ? (100 * (s.mem_total_kb - s.mem_available_kb) / s.mem_total_kb) : 0;
    const usedMemoryKb = s.mem_total_kb && s.mem_available_kb != null ? s.mem_total_kb - s.mem_available_kb : 0;
    const swapUsage = s.swap_total_kb ? (100 * (s.swap_total_kb - (s.swap_free_kb || 0)) / s.swap_total_kb) : 0;
    const usedSwapKb = s.swap_total_kb ? s.swap_total_kb - (s.swap_free_kb || 0) : 0;

    const totalStorageGb = s.storage_internal_total_kb == null ? (Number(t.storage_internal_total_gb) || 0) : Number(s.storage_internal_total_kb) / 1024 / 1024;
    const freeStorageGb = s.storage_internal_free_kb == null ? (Number(t.storage_internal_free_gb) || 0) : Number(s.storage_internal_free_kb) / 1024 / 1024;
    const usedStorageGb = Math.max(0, totalStorageGb - freeStorageGb);
    const storageUsage = totalStorageGb > 0 ? (100 * usedStorageGb / totalStorageGb) : 0;

    const network = s.network_interfaces || [];
    const temps = s.temperatures || [];
    const processes = s.top_processes || [];
    const sensors = state.sensorInventoryLoaded ? state.sensorInventory : (s.sensor_names || []);

    const hist = state.sensorHistory;
    const cpuHist = hist.map(h => Number(h.cpu) || 0);
    const ramHist = hist.map(h => Number(h.ram) || 0);
    const swapHist = hist.map(h => Number(h.swap) || 0);
    const storageHist = hist.map(h => Number(h.storage) || 0);
    const rxHist = hist.map(h => Number(h.rxRate) || 0);
    const txHist = hist.map(h => Number(h.txRate) || 0);
    const readHist = hist.map(h => Number(h.diskReadRate) || 0);
    const writeHist = hist.map(h => Number(h.diskWriteRate) || 0);
    const tcpHist = hist.map(h => Number(h.socketTcp) || 0);
    const udpHist = hist.map(h => Number(h.socketUdp) || 0);
    const battHist = hist.map(h => Number(h.battery) || 0);
    const tempHist = hist.map(h => Number(h.temp) || 0);

    const latest = hist.at(-1) || {};
    const currRxRate = Number(latest.rxRate) || 0;
    const currTxRate = Number(latest.txRate) || 0;
    const netPeakRate = Math.max(1024, ...rxHist, ...txHist);
    const totRx = network.reduce((acc, iface) => acc + (Number(iface.rx_bytes) || 0), 0);
    const totTx = network.reduce((acc, iface) => acc + (Number(iface.tx_bytes) || 0), 0);
    const usageType = state.dataUsageNetwork === 'mobile' ? 'mobile' : 'wifi';
    const usagePattern = usageType === 'wifi' ? /^(wlan|wifi)/i : /^(rmnet|ccmni|wwan|pdp)/i;
    const usageIfaces = network.filter((iface) => usagePattern.test(iface.name));
    const usageRx = usageIfaces.reduce((sum, iface) => sum + (Number(iface.rx_bytes) || 0), 0);
    const usageTx = usageIfaces.reduce((sum, iface) => sum + (Number(iface.tx_bytes) || 0), 0);
    const usageHistory = hist.map((sample) => ({ rx: Number(sample[`${usageType}Rx`]) || 0, tx: Number(sample[`${usageType}Tx`]) || 0, rxRate: Number(sample[`${usageType}RxRate`]) || 0, txRate: Number(sample[`${usageType}TxRate`]) || 0 }));
    const usageRxRate = Number(latest[`${usageType}RxRate`]) || 0, usageTxRate = Number(latest[`${usageType}TxRate`]) || 0;
    const avgRxRate = avg(rxHist);
    const avgTxRate = avg(txHist);

    const socketTotal = Number(latest.socketTotal || s.socket_total || 0);
    const socketTcp = Number(latest.socketTcp || s.socket_tcp || 0);
    const socketUdp = Number(latest.socketUdp || s.socket_udp || 0);

    const freqGhz = s.cpu_frequencies_mhz?.length ? (Math.max(...s.cpu_frequencies_mhz) / 1000).toFixed(2) : '2.00';
    const minFreqMhz = s.cpu_frequencies_mhz?.length ? (Math.min(...s.cpu_frequencies_mhz) / 1000).toFixed(2) : '1.00';
    const uptimeHours = s.uptime_secs ? Math.floor(s.uptime_secs / 3600) : 0;
    const uptimeMins = s.uptime_secs ? Math.floor((s.uptime_secs % 3600) / 60) : 0;

    const { allGroups, topAppsTable } = prepareTopApps({ processes, s, memUsage });

    // 11 Subtab Views matching the Rust app
    const views = {
      overview: () => renderOverviewView({
          currentCpu, s, freqGhz, avg, cpuHist, peak, memUsage, kb, usedMemoryKb,
          ramHist, swapUsage, usedSwapKb, swapHist, storageUsage, usedStorageGb, totalStorageGb,
          freeStorageGb, storageHist, netPeakRate, currRxRate, currTxRate, txHist,
          rxHist, totTx, totRx, avgTxRate, avgRxRate, socketTotal, socketTcp, socketUdp,
          tcpHist, udpHist, network, onOff, temps, sensors,
      }),

      'top-apps': topAppsTable,

      cpu: () => renderCpuView({
          s, freqGhz, t, currentCpu, avg, cpuHist, peak, minFreqMhz, uptimeHours,
          uptimeMins, hist,
      }),

      ram: () => renderRamView({
          s, kb, ramHist, memUsage, usedMemoryKb, avg, peak, swapUsage, usedSwapKb,
          swapHist,
      }),

      gpu: () => renderGpuView({ s, t }),

      storage: () => renderStorageView({ s, t, latest, avg, readHist, peak, writeHist }),

      wifi: () => renderWifiView({ network, hist, latest, onOff, s, avg, peak }),

      cellular: () => renderCellularView({ s, network, latest, hist }),

      'data-usage': () => renderDataUsageView({
          usageType, usageRx, usageTx, usageHistory, usageRxRate, usageTxRate, usageIfaces,
          hist,
      }),

      power: () => renderPowerView({ s, hist, peak, battHist, avg, tempHist, uptimeHours, uptimeMins }),

      bluetooth: () => renderBluetoothView({ onOff, s }),

      temperature: () => renderTemperatureView({ temps, s, avg, tempHist, peak, sensors })
    };

    const activeView = state.sensorsView in views ? views[state.sensorsView]() : views.overview();

    content.innerHTML = `
      <div class="sensors-container">
        <nav class="sensors-subnav-bar" aria-label="Sensor subtabs">
          ${subtabs.map(([id, label, iconCode]) => `
            <button class="sensors-subtab-pill ${state.sensorsView === id ? 'active' : ''}" data-sensor-view="${id}">
              <span class="icon">${icon(iconCode)}</span>
              <span>${escapeHtml(label)}</span>
            </button>
          `).join('')}
        </nav>

        <main class="sensors-view-main">
          ${activeView}
        </main>
      </div>
    `;

    updateHeaderTelemetryControls();

    // Task Manager & Sensor Event Wiring
    const filter = $('#sensor-app-filter');
    if (filter) {
      filter.oninput = () => {
        state.topAppsSearch = filter.value;
        state.sensorFilter = filter.value;
        renderSensors();
        const next = $('#sensor-app-filter');
        if (next) {
          next.focus();
          next.setSelectionRange(next.value.length, next.value.length);
        }
      };
    }
    const clearFilter = $('#sensor-app-filter-clear');
    if (clearFilter) {
      clearFilter.onclick = () => {
        state.topAppsSearch = '';
        state.sensorFilter = '';
        renderSensors();
      };
    }

    const tmCadence = $('#tm-refresh-cadence');
    if (tmCadence) {
      tmCadence.onchange = () => {
        state.sensorsCadence = Number(tmCadence.value);
        updateHeaderTelemetryControls();
        clearTimeout(state.sensorTimer);
        if (state.sensorsCadence > 0) {
          state.sensorTimer = setTimeout(pollSensors, state.sensorsCadence);
        }
      };
    }

    document.querySelectorAll('.tm-header-cell[data-sort]').forEach(el => {
      el.onclick = () => {
        const col = el.dataset.sort;
        if (state.topAppsSort === col) {
          state.topAppsSortDesc = !state.topAppsSortDesc;
        } else {
          state.topAppsSort = col;
          state.topAppsSortDesc = (col !== 'name');
        }
        renderSensors();
      };
    });

    document.querySelectorAll('[data-toggle-group]').forEach(btn => {
      btn.onclick = (e) => {
        e.stopPropagation();
        const key = btn.dataset.toggleGroup;
        if (!state.topAppsExpandedGroups) state.topAppsExpandedGroups = new Set();
        if (state.topAppsExpandedGroups.has(key)) {
          state.topAppsExpandedGroups.delete(key);
        } else {
          state.topAppsExpandedGroups.add(key);
        }
        renderSensors();
      };
    });

    document.querySelectorAll('[data-toggle-section]').forEach(row => {
      row.onclick = () => {
        const sec = row.dataset.toggleSection;
        if (sec === 'apps') {
          state.topAppsAppsExpanded = state.topAppsAppsExpanded === false;
        } else if (sec === 'bg') {
          state.topAppsBgExpanded = !state.topAppsBgExpanded;
        }
        renderSensors();
      };
    });

    document.querySelectorAll('.tm-row[data-pid]').forEach(row => {
      row.onclick = (e) => {
        if (e.target.closest('[data-toggle-group]')) return;
        const pid = Number(row.dataset.pid);
        state.topAppsSelectedPid = (state.topAppsSelectedPid === pid ? null : pid);
        renderSensors();
      };
    });

    const endTask = $('#tm-btn-end-task');
    if (endTask && state.topAppsSelectedPid) {
      endTask.onclick = async () => {
        const pid = state.topAppsSelectedPid;
        if (!pid) return;
        const group = allGroups.find((processGroup) => processGroup.pids.includes(pid));
        try {
          const packageName = group?.key;
          if (group?.isApp && /^[A-Za-z0-9_]+(?:\.[A-Za-z0-9_]+)+$/.test(packageName || '')) await action('stop_app', packageName);
          else await action('kill_process', String(pid));
          state.topAppsSelectedPid = null;
          await pollSensors(true);
        } catch { /* The action helper reports ADB permission and process errors. */ }
      };
    }

    if (state.sensorsView === 'temperature' && !state.sensorInventoryLoaded && !state.sensorInventoryLoading && state.serial) {
      state.sensorInventoryLoading = true;
      const serial = state.serial;
      invokeOrFail('adb_data', { serial, section: 'sensor_inventory', path: null }).then(names => {
        if (state.serial === serial) {
          state.sensorInventory = names;
          state.sensorInventoryLoaded = true;
        }
      }).catch(error => toast(String(error), true)).finally(() => {
        state.sensorInventoryLoading = false;
        if (state.tab === 'hardware-sensors' && state.serial === serial) {
          renderHardwareSensors();
        } else if (state.tab === 'sensors' && state.sensorsView === 'temperature' && state.serial === serial) {
          renderSensors();
        }
      });
    }

    clearTimeout(state.sensorTimer);
    if (state.tab === 'sensors' && !document.hidden && state.sensorsCadence > 0) {
      state.sensorTimer = setTimeout(pollSensors, state.sensorsCadence);
    }
  }
