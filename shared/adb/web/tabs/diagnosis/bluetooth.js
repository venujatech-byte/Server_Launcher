import { renderBigStatCard } from './charts.js';
import { escapeHtml } from '../../runtime.js';

export function renderBluetoothView({ onOff, s }) {
    return `
        <div class="sensors-stat-grid">
          ${renderBigStatCard({
            iconCode: 'e14f',
            title: 'BLUETOOTH RADIO',
            heroVal: onOff(s.bluetooth_enabled),
            heroUnit: '',
            subtitle: 'Android global Bluetooth setting',
            leftStat: 'RADIO',
            rightStat: s.bluetooth_enabled ? 'ONLINE' : 'OFFLINE',
            data: [s.bluetooth_enabled ? 1 : 0, s.bluetooth_enabled ? 1 : 0],
            maxVal: 1,
            dottedRatio: 0.5,
            color: 'var(--accent)'
          })}
          ${renderBigStatCard({
            iconCode: 'e14f',
            title: 'ADAPTER STATE',
            heroVal: s.bluetooth_enabled ? 'Enabled' : 'Disabled',
            heroUnit: '',
            subtitle: 'Host Bluetooth controller',
            leftStat: 'STATE',
            rightStat: s.bluetooth_enabled ? 'ACTIVE' : 'IDLE',
            data: [s.bluetooth_enabled ? 1 : 0, s.bluetooth_enabled ? 1 : 0],
            maxVal: 1,
            dottedRatio: 0.5,
            color: 'var(--accent)'
          })}
        </div>

        <section class="card">
          <div class="card-head">
            <h2>Bluetooth Status & Radio Controllers</h2>
            <span class="chip">SETTINGS INTEGRATION</span>
          </div>
          <div class="kv">
            <div><small>Adapter</small><b>${escapeHtml(s.bluetooth_name || 'Unavailable')}</b></div>
            <div><small>Connection</small><b>${escapeHtml(s.bluetooth_connection_state || 'Unavailable')}</b></div>
            <div><small>Active accessory</small><b>${escapeHtml(s.bluetooth_active_device || 'None reported')}</b></div>
            <div><small>Scan mode</small><b>${escapeHtml(s.bluetooth_scan_mode || 'Unavailable')}</b></div>
          </div>
          <p class="subtle">Paired accessories: ${(s.bluetooth_bonded_devices || []).map(escapeHtml).join(', ') || 'None reported'}</p>
          <p class="subtle">Profiles: ${(s.bluetooth_profiles || []).map(escapeHtml).join(', ') || 'Unavailable'}</p>
          <button class="button" data-action="bluetooth_auto_connect">Pair / connect on device</button>
        </section>
      `;
}
