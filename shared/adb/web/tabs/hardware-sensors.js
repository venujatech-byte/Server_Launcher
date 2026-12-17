import { $, content, empty, escapeHtml, icon, invokeOrFail, state, toast } from '../runtime.js';

export function renderHardwareSensors() {
    if (!state.sensorInventoryLoaded) {
      content.innerHTML = `<section class="card">${state.sensorInventoryLoading ? 'Reading Android sensors…' : 'Loading Android sensors…'}</section>`;
      if (!state.sensorInventoryLoading && state.serial) {
        state.sensorInventoryLoading = true;
        const serial = state.serial;
        Promise.all([
          invokeOrFail('adb_data', { serial, section: 'sensor_inventory', path: null }),
          invokeOrFail('adb_data', { serial, section: 'sensor_readings', path: null })
        ]).then(([names, readings]) => {
          if (state.serial === serial) {
            state.sensorInventory = names;
            state.sensorReadings = readings;
            state.sensorSelected = names[0] || '';
            state.sensorInventoryLoaded = true;
          }
        }).catch((error) => {
          if (state.serial === serial) state.sensorInventoryLoaded = true;
          toast(String(error), true);
        }).finally(() => {
          state.sensorInventoryLoading = false;
          if (state.tab === 'hardware-sensors' && state.serial === serial) renderHardwareSensors();
        });
      }
      return;
    }
    const category = (name) => /fingerprint/i.test(name) ? 'Biometrics'
      : /(accelerometer|gyroscope|magnetometer|rotation|gravity|linear acceleration|step counter|step detector)/i.test(name) ? 'Motion & orientation'
      : /(ambient light|proximity|pressure|temperature|humidity)/i.test(name) ? 'Environment'
      : /(heart|health)/i.test(name) ? 'Health' : 'Other';
    const groups = new Map();
    for (const name of state.sensorInventory) {
      const kind = category(name);
      if (!groups.has(kind)) groups.set(kind, []);
      groups.get(kind).push(name);
    }
    const selected = state.sensorSelected || state.sensorInventory[0] || '';
    state.sensorSelected = selected;
    const reading = state.sensorReadings.find((item) => item.name.toLowerCase() === selected.toLowerCase());
    const labels = /accelerometer|gyroscope|magnetometer/i.test(selected) ? ['X', 'Y', 'Z', 'W'] : /light|als/i.test(selected) ? ['Illuminance', 'Value 2', 'Value 3'] : /proximity/i.test(selected) ? ['Distance', 'Value 2', 'Value 3'] : [];
    content.innerHTML = `<section class="card"><div class="card-head"><div><h2>Sensor readings</h2><span class="subtle">${state.sensorInventory.length} hardware sensors · latest Android events</span></div><button class="button" id="sensor-readings-refresh" ${state.sensorInventoryLoading ? 'disabled' : ''}>${icon('e145')} Refresh readings</button></div>${state.sensorInventory.length ? `<div class="sensor-inspector"><aside class="sensor-inspector-list" aria-label="Hardware sensors">${[...groups].map(([kind, names]) => `<div class="sensor-inspector-group"><span class="sensor-inspector-heading">${escapeHtml(kind)}</span>${names.map((name) => `<button class="sensor-inspector-item ${name === selected ? 'active' : ''}" data-sensor-select="${escapeHtml(name)}"><span class="icon">&#xe186;</span><span>${escapeHtml(name)}</span><i class="${state.sensorReadings.some((item) => item.name.toLowerCase() === name.toLowerCase()) ? 'has-reading' : ''}"></i></button>`).join('')}</div>`).join('')}</aside><section class="sensor-reading-panel"><div class="sensor-reading-title"><div><span class="eyebrow">SELECTED SENSOR</span><h3>${escapeHtml(selected)}</h3></div><span class="chip ${reading ? 'sensor-live-chip' : ''}">${reading ? 'EVENT AVAILABLE' : 'NO RECENT EVENT'}</span></div>${reading ? `<div class="sensor-reading-values">${reading.values.map((value, index) => `<article class="sensor-reading-value"><span>${escapeHtml(labels[index] || `Value ${index + 1}`)}</span><b>${Number(value).toFixed(3)}</b></article>`).join('')}</div><div class="sensor-reading-meta">Latest cached event · ${escapeHtml(reading.time || 'time unavailable')}</div>` : `<div class="sensor-reading-empty"><span class="icon">&#xe1ae;</span><b>No recent reading</b><span>Android only reports values after an app or system service activates this sensor.</span></div>`}</section></div>` : empty('No sensor inventory available', 'Android SensorService did not report hardware sensors.')}</section>`;
    $('#sensor-readings-refresh').onclick = async () => {
      const serial = state.serial;
      const button = $('#sensor-readings-refresh');
      button.disabled = true;
      try { state.sensorReadings = await invokeOrFail('adb_data', { serial, section: 'sensor_readings', path: null }); }
      catch (error) { toast(String(error), true); }
      finally { if (state.tab === 'hardware-sensors' && state.serial === serial) renderHardwareSensors(); }
    };
    content.querySelectorAll('[data-sensor-select]').forEach((button) => {
      button.onclick = () => { state.sensorSelected = button.dataset.sensorSelect; renderHardwareSensors(); };
    });
  }
