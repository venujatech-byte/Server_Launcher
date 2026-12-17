import { formatBytes, formatRate, renderBigStatCard, renderWaveformChartSvg } from './charts.js';
import { empty, escapeHtml } from '../../runtime.js';

export function renderDataUsageView({
    usageType, usageRx, usageTx, usageHistory, usageRxRate, usageTxRate, usageIfaces,
    hist,
}) {
    return `
        <div class="toolbar" role="group" aria-label="Data usage network">
          <button class="button ${usageType === 'wifi' ? 'tonal' : ''}" data-data-network="wifi" aria-pressed="${usageType === 'wifi'}">Wi-Fi</button>
          <button class="button ${usageType === 'mobile' ? 'tonal' : ''}" data-data-network="mobile" aria-pressed="${usageType === 'mobile'}">Mobile data</button>
        </div>
        <div class="sensors-stat-grid">
          ${renderBigStatCard({
            iconCode: 'e125',
            title: 'TOTAL TRANSFERRED',
            heroVal: formatBytes(usageRx + usageTx),
            heroUnit: '',
            subtitle: `${usageType === 'wifi' ? 'Wi-Fi' : 'Mobile data'} interfaces`,
            leftStat: 'RX + TX',
            rightStat: 'TOTAL',
            data: usageHistory.map(h => h.rxRate + h.txRate),
            maxVal: Math.max(1024, ...usageHistory.map(h => h.rxRate + h.txRate)),
            dottedRatio: 0.5,
            color: 'var(--accent)'
          })}
          ${renderBigStatCard({
            iconCode: 'e042',
            title: 'TOTAL RECEIVED',
            heroVal: formatBytes(usageRx),
            heroUnit: '',
            subtitle: `Cumulative downlink · ${formatRate(usageRxRate)} now`,
            leftStat: 'RECEIVED',
            rightStat: usageType.toUpperCase(),
            data: usageHistory.map(h => h.rxRate),
            maxVal: Math.max(1024, ...usageHistory.map(h => h.rxRate)),
            dottedRatio: 0.5,
            color: '#38bdf8'
          })}
          ${renderBigStatCard({
            iconCode: 'e04a',
            title: 'TOTAL SENT',
            heroVal: formatBytes(usageTx),
            heroUnit: '',
            subtitle: `Cumulative uplink · ${formatRate(usageTxRate)} now`,
            leftStat: 'SENT',
            rightStat: usageType.toUpperCase(),
            data: usageHistory.map(h => h.txRate),
            maxVal: Math.max(1024, ...usageHistory.map(h => h.txRate)),
            dottedRatio: 0.5,
            color: '#a78bfa'
          })}
          ${renderBigStatCard({
            iconCode: 'e1ae',
            title: 'ACTIVE INTERFACES',
            heroVal: `${usageIfaces.length}`,
            heroUnit: 'ifaces',
            subtitle: 'Reported by Linux kernel',
            leftStat: 'KERNEL',
            rightStat: 'NETWORKS',
            data: Array(hist.length).fill(usageIfaces.length),
            maxVal: usageIfaces.length || 1,
            dottedRatio: 0.9,
            color: 'var(--accent)'
          })}
        </div>

        ${renderWaveformChartSvg({
          title: `${usageType === 'wifi' ? 'Wi-Fi' : 'Mobile data'} Traffic · 60s Trend`,
          series: [
            { label: 'Download speed', data: usageHistory.map(h => h.rxRate), color: '#38bdf8' },
            { label: 'Upload speed', data: usageHistory.map(h => h.txRate), color: 'var(--accent)' }
          ],
          height: 200,
          suffix: ' B/s'
        })}

        <section class="card">
          <div class="card-head">
            <div>
              <h2>Interface Data Counters</h2>
              <div class="subtle">Cumulative bytes reported by Android kernel since device boot</div>
            </div>
          </div>
          ${usageIfaces.length ? `
            <div class="table-wrap">
              <table class="table">
                <thead><tr><th>Interface</th><th>Received</th><th>Transmitted</th><th>Total</th></tr></thead>
                <tbody>
                  ${usageIfaces.map(n => `
                    <tr>
                      <td class="mono"><b>${escapeHtml(n.name)}</b></td>
                      <td>↓ ${formatBytes(n.rx_bytes)}</td>
                      <td>↑ ${formatBytes(n.tx_bytes)}</td>
                      <td><b>${formatBytes(Number(n.rx_bytes) + Number(n.tx_bytes))}</b></td>
                    </tr>
                  `).join('')}
                </tbody>
              </table>
            </div>
          ` : empty('No matching interface counters', `No ${usageType === 'wifi' ? 'Wi-Fi' : 'mobile data'} interface counters are exposed by the device.`)}
        </section>
      `;
}
