import {
    $, action, content, escapeHtml, icon, invoke, invokeOrFail, loadData, setConnection,
    showPageLoading, state, tabKinds, tabNames, toast, updateHeaderTelemetryControls,
} from './runtime.js';
import { overview } from './tabs/overview.js';
import { loadPhotoPage, renderPhotos } from './tabs/photos.js';
import { renderScreen } from './tabs/screen.js';
import { renderMessages } from './tabs/messages.js';
import { renderCalls } from './tabs/calls.js';
import { renderNotifications } from './tabs/notifications.js';
import { pollSensors, renderSensors } from './tabs/diagnosis.js';
import { renderHardwareSensors } from './tabs/hardware-sensors.js';
import { renderStorage } from './tabs/storage.js';
import { renderApps } from './tabs/apps.js';
import { renderClipboard } from './tabs/clipboard.js';
import { renderTerminal } from './tabs/terminal.js';
import { renderWireless } from './tabs/wireless.js';
import { renderFirmware } from './tabs/customization.js';

(() => {
  let currentLoadToken = 0;

  function selectTab(tab) {
    if (!tabNames[tab]) return;
    if (tab !== 'photos') { state.photosObserver?.disconnect(); state.photosObserver = null; }
    clearInterval(state.screenTimer); state.screenTimer = null;
    state.tab = tab; document.body.classList.toggle('communications-style', ['messages', 'calls', 'apps'].includes(tab)); document.querySelectorAll('.nav-item').forEach((n) => n.classList.toggle('active', n.dataset.tab === tab));
    if (window.innerWidth <= 760) document.querySelector(`.nav-item[data-tab="${tab}"]`)?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    clearTimeout(state.sensorTimer); state.sensorTimer = null;
    $('#page-title').textContent = tabNames[tab]; $('#eyebrow').textContent = `ANDROID DEVICE / ${tab.toUpperCase()}`;
    updateHeaderTelemetryControls();
    if (tab !== 'overview') {
      showPageLoading(tabNames[tab]);
    }
    void renderTab();
  }
  async function refreshDevices() {
    try {
      const devices = await invokeOrFail('adb_devices'); state.devices = devices;
      const online = devices.filter((d) => d.state === 'device');
      const picker = $('#device-select');
      if (!online.some((d) => d.serial === state.serial)) state.serial = online[0]?.serial ?? '';
      if (state.photosCacheSerial !== state.serial) {
        state.photosCacheSerial = state.serial; state.photosCursor = null; state.photosTotal = null; state.photosHasMore = true; state.photosPageLoading = false;
        state.photosThumbs = {}; state.photosThumbLoading.clear(); state.photosCache = {}; state.photosSelected.clear();
        state.storageVolumes = null; state.storageVolumesSerial = ''; state.filesView = 'drives'; state.path = '/sdcard'; state.filesSelectedPath = ''; state.filesSearch = ''; state.filesSearchOpen = false; state.filesClipboard = null; state.filesThumbs = {}; state.filesThumbLoading = new Set();
      }
      if (state.sensorHistory.length && state.sensorHistorySerial !== state.serial) { state.sensorHistory = []; state.sensorHistorySerial = state.serial; }
      if (state.sensorInventorySerial !== state.serial) { state.sensorInventory = []; state.sensorReadings = []; state.sensorSelected = ''; state.sensorInventorySerial = state.serial; state.sensorInventoryLoaded = false; }
      picker.innerHTML = online.length ? online.map((d) => `<option value="${escapeHtml(d.serial)}" ${d.serial === state.serial ? 'selected' : ''}>${escapeHtml(d.model || d.serial)}</option>`).join('') : '<option value="">No authorized device</option>';
      state.device = online.find((d) => d.serial === state.serial) || null;
      setConnection(Boolean(state.device), state.device ? `Connected · ${state.device.state}` : 'No authorized ADB device');
      $('#device-model').textContent = state.device?.model || 'No device selected';
      if (!state.device) { content.innerHTML = `<div class="card empty"><div class="empty-icon">${icon("e163")}</div><b>No Android device connected</b><span>Connect a device, enable USB debugging, and approve the computer’s RSA prompt.</span><button class="button tonal" id="retry-devices">Check again</button></div>`; return; }
      if (state.telemetry?.serial !== state.serial) state.telemetry = null;
      if (!state.telemetry) await refreshTelemetry();
    } catch (error) { setConnection(false, 'ADB unavailable'); content.innerHTML = `<div class="card empty"><div class="empty-icon">${icon("e1ae")}</div><b>Could not reach ADB</b><span>${escapeHtml(error)}</span><button class="button tonal" id="retry-devices">Retry</button></div>`; }
  }
  async function refreshTelemetry() {
    if (!state.serial) return;
    try { state.telemetry = await invokeOrFail('adb_telemetry', { serial: state.serial }); state.telemetry.serial = state.serial; state.lastTelemetry = Date.now(); await renderTab(); }
    catch (e) { toast(String(e), true); }
  }
  async function renderTab() {
    if (!state.device) return;
    const loadToken = ++currentLoadToken;
    const targetTab = state.tab;
    if (targetTab === 'overview') { content.innerHTML = overview(); return; }
    if (tabKinds[targetTab]) {
      showPageLoading(tabNames[targetTab]);
      if (targetTab === 'photos') await loadPhotoPage(true);
      else if (targetTab === 'storage' && state.filesView === 'drives') state.data = [];
      else await loadData(tabKinds[targetTab], state.path);
      if (loadToken !== currentLoadToken || state.tab !== targetTab) return;
    }
    if (!state.device || state.tab !== targetTab) return;
    switch (targetTab) {
      case 'screen': return renderScreen();
      case 'messages': return renderMessages();
      case 'calls': return renderCalls();
      case 'photos': return renderPhotos();
      case 'notifications': return renderNotifications();
      case 'sensors': return renderSensors();
      case 'hardware-sensors': return renderHardwareSensors();
      case 'storage': return renderStorage(renderTab);
      case 'apps': return renderApps();
      case 'clipboard': return renderClipboard();
      case 'terminal': return renderTerminal();
      case 'wireless': return renderWireless(renderTab);
      case 'firmware': return renderFirmware();
    }
  }
  async function refreshCurrent() {
    if (state.tab === 'calls') state.contacts = null;
    const btn = $('#refresh');
    if (btn) btn.classList.add('refreshing');
    try {
      if (state.tab === 'overview') {
        await refreshTelemetry();
      } else if (state.tab === 'storage') {
        state.storageVolumesSerial = '';
        await renderTab();
      } else if (state.tab === 'sensors') {
        await pollSensors(true);
      } else {
        showPageLoading(tabNames[state.tab]);
        await renderTab();
      }
    } finally {
      if (btn) btn.classList.remove('refreshing');
    }
  }

  document.addEventListener('click', async (event) => {
    const copyBtn = event.target.closest('[data-copy]');
    if (copyBtn) {
      try {
        await navigator.clipboard.writeText(copyBtn.dataset.copy);
        toast(`Copied ${copyBtn.dataset.copy}`);
      } catch {
        toast(`Copied: ${copyBtn.dataset.copy}`);
      }
      return;
    }
    const sensorTab = event.target.closest('[data-sensor-view]'); if (sensorTab) { state.sensorsView=sensorTab.dataset.sensorView; renderSensors(); return; }
    const dataNetwork = event.target.closest('[data-data-network]'); if (dataNetwork) { state.dataUsageNetwork = dataNetwork.dataset.dataNetwork; renderSensors(); return; }
    const powerPresetBtn = event.target.closest('[data-power-preset]'); if (powerPresetBtn) { state.powerPreset = powerPresetBtn.dataset.powerPreset; renderSensors(); return; }
    const gpuPresetBtn = event.target.closest('[data-gpu-preset]'); if (gpuPresetBtn) { state.gpuPreset = gpuPresetBtn.dataset.gpuPreset; renderSensors(); return; }
    const tab = event.target.closest('[data-tab]'); if (tab) { selectTab(tab.dataset.tab); return; }
    if (event.target.closest('[data-refresh]') || event.target.closest('#refresh')) { await refreshCurrent(); return; }
    const button=event.target.closest('[data-action]'); if (button) {
      if (['delete_file','delete_photo'].includes(button.dataset.action) && !window.confirm('Delete this item from the Android device?')) return;
      if (button.dataset.action === 'reboot' && button.dataset.value !== 'system' && !window.confirm(`Restart device to ${button.dataset.value}?`)) return;
      button.disabled=true;
      try { await action(button.dataset.action,button.dataset.value || ''); if (['delete_photo','delete_file'].includes(button.dataset.action)) await renderTab(); }
      catch {} finally { button.disabled=false; }
    }
    if(event.target.closest('#retry-devices')) await refreshDevices();
  });
  $('#device-select').addEventListener('change', async e => { state.serial=e.target.value; state.telemetry=null; await refreshDevices(); });
  $('#refresh').addEventListener('click', () => void refreshCurrent());
  const headerCadence = $('#sensor-cadence');
  if (headerCadence) {
    headerCadence.addEventListener('change', () => {
      state.sensorsCadence = Number(headerCadence.value);
      updateHeaderTelemetryControls();
      clearTimeout(state.sensorTimer);
      if (state.sensorsCadence > 0) {
        state.sensorTimer = setTimeout(pollSensors, state.sensorsCadence);
      }
    });
  }
  async function syncTheme() {
    if (!invoke) return;
    try {
      const t = await invoke('adb_theme_info');
      if (t) {
        const root = document.documentElement.style;
        if (t.bg) root.setProperty('--bg', t.bg);
        if (t.side) root.setProperty('--side', t.side);
        if (t.surface) root.setProperty('--surface', t.surface);
        if (t.surface2) root.setProperty('--surface2', t.surface2);
        if (t.well) root.setProperty('--well', t.well);
        if (t.line) root.setProperty('--line', t.line);
        if (t.text) root.setProperty('--text', t.text);
        if (t.muted) root.setProperty('--muted', t.muted);
        if (t.dim) root.setProperty('--dim', t.dim);
        if (t.accent) root.setProperty('--accent', t.accent);
        if (t.accent_strong) root.setProperty('--accent-strong', t.accent_strong);
        if (t.accent_soft) root.setProperty('--accent-soft', t.accent_soft);
        if (t.accent_text) root.setProperty('--accent-text', t.accent_text);
        document.documentElement.setAttribute('data-theme', t.theme);
        document.documentElement.style.colorScheme = t.is_dark ? 'dark' : 'light';
      }
    } catch {}
  }

  document.addEventListener('visibilitychange', () => {
    if (document.hidden) {
      clearInterval(state.screenTimer);
      state.screenTimer = null;
      clearTimeout(state.sensorTimer);
      state.sensorTimer = null;
    } else {
      void syncTheme();
      if (state.tab === 'sensors' && state.serial) void pollSensors(true);
    }
  });

  window.addEventListener('focus', () => { void syncTheme(); });

  (async () => {
    if (!invoke) {
      content.innerHTML = `<div class="card empty"><b>Tauri runtime is unavailable</b><span>Open DroidM from Server Launcher.</span></div>`;
      return;
    }
    try {
      state.serial = await invoke('adb_initial_serial') || '';
      await syncTheme();
      await refreshDevices();
    } catch(e) { toast(String(e), true); }

  })();
})();
