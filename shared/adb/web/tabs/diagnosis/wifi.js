import { formatBytes, formatRate, renderBigStatCard, renderWaveformChartSvg } from './charts.js';
import { empty, escapeHtml } from '../../runtime.js';

export function renderWifiView({ network, hist, latest, onOff, s, avg, peak }) {
        const wifiIfaces = network.filter((iface) => /^(wlan|wifi)/i.test(iface.name));
        const wifiRx = wifiIfaces.reduce((sum, iface) => sum + (Number(iface.rx_bytes) || 0), 0);
        const wifiTx = wifiIfaces.reduce((sum, iface) => sum + (Number(iface.tx_bytes) || 0), 0);
        const wifiRxHist = hist.map((sample) => Number(sample.wifiRxRate) || 0);
        const wifiTxHist = hist.map((sample) => Number(sample.wifiTxRate) || 0);
        const wifiRxRate = Number(latest.wifiRxRate) || 0, wifiTxRate = Number(latest.wifiTxRate) || 0;
        return `
        <div class="sensors-stat-grid">
          ${renderBigStatCard({
            iconCode: 'e1ae',
            title: 'WI-FI RADIO',
            heroVal: onOff(s.wifi_enabled),
            heroUnit: '',
            subtitle: 'Android global Wi-Fi setting',
            leftStat: 'RADIO',
            rightStat: s.wifi_enabled ? 'ONLINE' : 'OFFLINE',
            data: [s.wifi_enabled ? 1 : 0, s.wifi_enabled ? 1 : 0],
            maxVal: 1,
            dottedRatio: 0.5,
            color: 'var(--accent)'
          })}
          ${renderBigStatCard({
            iconCode: 'e125',
            title: 'INTERFACES',
            heroVal: `${wifiIfaces.length}`,
            heroUnit: 'reported',
            subtitle: 'Exposed via /proc/net/dev',
            leftStat: 'IFACES',
            rightStat: 'COUNT',
            data: Array(wifiRxHist.length).fill(wifiIfaces.length),
            maxVal: wifiIfaces.length || 1,
            dottedRatio: 0.9,
            color: '#38bdf8'
          })}
          ${renderBigStatCard({
            iconCode: 'e042',
            title: 'CURRENT RX',
            heroVal: formatRate(wifiRxRate),
            heroUnit: '',
            subtitle: 'Live Wi-Fi downlink',
            leftStat: `AVG ${formatRate(avg(wifiRxHist))}`,
            rightStat: `PEAK ${formatRate(peak(wifiRxHist))}`,
            data: wifiRxHist,
            maxVal: Math.max(1024, ...wifiRxHist),
            dottedRatio: 0.3,
            color: '#38bdf8'
          })}
          ${renderBigStatCard({
            iconCode: 'e04a',
            title: 'CURRENT TX',
            heroVal: formatRate(wifiTxRate),
            heroUnit: '',
            subtitle: 'Live Wi-Fi uplink',
            leftStat: `AVG ${formatRate(avg(wifiTxHist))}`,
            rightStat: `PEAK ${formatRate(peak(wifiTxHist))}`,
            data: wifiTxHist,
            maxVal: Math.max(1024, ...wifiTxHist),
            dottedRatio: 0.3,
            color: 'var(--accent)'
          })}
        </div>

        ${renderWaveformChartSvg({
          title: 'Wi-Fi Throughput · 60s Window',
          series: [
            { label: 'Received (Downlink)', data: wifiRxHist, color: '#38bdf8' },
            { label: 'Transmitted (Uplink)', data: wifiTxHist, color: 'var(--accent)' }
          ],
          height: 200,
          suffix: ' B/s'
        })}

        <section class="card wifi-usage-card">
          <div class="card-head"><div><h2>Wi-Fi interface totals</h2><span class="subtle">Wireless interfaces only · totals since boot</span></div><span class="chip">${wifiIfaces.length} interfaces</span></div>
          <div class="wifi-usage-totals"><div><small>RECEIVED</small><b>${formatBytes(wifiRx)}</b></div><div><small>SENT</small><b>${formatBytes(wifiTx)}</b></div><div><small>LIVE DOWNLOAD</small><b>${formatRate(wifiRxRate)}</b></div><div><small>LIVE UPLOAD</small><b>${formatRate(wifiTxRate)}</b></div></div>
          ${wifiIfaces.length ? `<div class="storage-device-list">${wifiIfaces.map((iface) => `<article class="storage-device-row"><b>${escapeHtml(iface.name)}</b><span>↓ ${formatBytes(iface.rx_bytes)}</span><span>↑ ${formatBytes(iface.tx_bytes)}</span></article>`).join('')}</div>` : empty('No Wi-Fi counters', 'Android did not expose a wlan or wifi interface.')}
        </section>
      `;
      }
