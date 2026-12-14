import { escapeHtml, val } from '../../runtime.js';
import { renderBigStatCard, renderSparklineSvg, renderWaveformChartSvg } from './charts.js';

export function renderCpuView({
    s, freqGhz, t, currentCpu, avg, cpuHist, peak, minFreqMhz, uptimeHours,
    uptimeMins, hist,
}) {
    return `
        <section class="card sensor-cpu-head">
          <div class="card-head">
            <div>
              <h2>${escapeHtml(val(s.cpu_model))}</h2>
              <div class="subtle mono">${s.cpu_cores || '—'} cores · ${freqGhz} GHz · ${escapeHtml(val(t.cpu_abi))}</div>
            </div>
            <span class="chip">ANDROID LIVE</span>
          </div>
        </section>

        <div class="sensors-stat-grid">
          ${renderBigStatCard({
            iconCode: 'e181',
            title: 'CPU LOAD',
            heroVal: currentCpu.toFixed(1),
            heroUnit: '%',
            subtitle: `${s.cpu_cores || '—'} cores active`,
            leftStat: `AVG ${avg(cpuHist).toFixed(0)}%`,
            rightStat: `PEAK ${peak(cpuHist).toFixed(0)}%`,
            data: cpuHist,
            maxVal: 100,
            dottedRatio: 0.12,
            color: 'var(--accent)'
          })}
          ${renderBigStatCard({
            iconCode: 'e186',
            title: 'FREQUENCY',
            heroVal: freqGhz,
            heroUnit: 'GHz',
            subtitle: `Min ${minFreqMhz} GHz`,
            leftStat: 'SCALING',
            rightStat: `${freqGhz} GHz`,
            data: cpuHist,
            maxVal: 100,
            dottedRatio: 0.5,
            color: 'var(--accent)'
          })}
          ${renderBigStatCard({
            iconCode: 'e085',
            title: 'ONLINE CORES',
            heroVal: `${s.cpu_cores || '—'}`,
            heroUnit: 'cores',
            subtitle: 'Kernel /proc/cpuinfo',
            leftStat: 'TOPOLOGY',
            rightStat: 'SMP',
            data: Array(cpuHist.length).fill(s.cpu_cores || 4),
            maxVal: s.cpu_cores || 8,
            dottedRatio: 0.9,
            color: 'var(--accent)'
          })}
          ${renderBigStatCard({
            iconCode: 'e145',
            title: 'UPTIME',
            heroVal: `${uptimeHours}h ${uptimeMins}m`,
            heroUnit: '',
            subtitle: 'Since device boot',
            leftStat: 'KERNEL',
            rightStat: 'ONLINE',
            data: cpuHist,
            maxVal: 100,
            dottedRatio: 0.3,
            color: 'var(--accent)'
          })}
        </div>

        ${renderWaveformChartSvg({
          title: 'CPU Utilization · 60s Window',
          series: [{ label: 'Total CPU', data: cpuHist, color: 'var(--accent)' }],
          height: 200,
          benchmarkVal: 50
        })}

        <div class="cores-section-header">
          <h2>Per-Core Telemetry</h2>
          <span class="subtle mono">${s.cpu_cores || 0} physical/logical cores</span>
        </div>
        <div class="cores-grid">
          ${Array.from({ length: s.cpu_cores || 0 }, (_, i) => {
            const coreKey = `cpu${i}`;
            const coreHist = hist.map(h => Number(h.cores?.[coreKey]) || 0);
            const val = coreHist.at(-1) ?? 0;
            const f = s.cpu_frequencies_mhz?.[i] ? `${(Number(s.cpu_frequencies_mhz[i]) / 1000).toFixed(2)} GHz` : 'Online';
            return `
              <article class="card core-card">
                <div class="core-card-head">
                  <span class="core-name">Core ${i}</span>
                  <b class="core-val">${val.toFixed(0)}%</b>
                </div>
                <div class="core-card-sub">${f}</div>
                <div class="core-card-chart">${renderSparklineSvg(coreHist, 100, 0.5, 'var(--accent)')}</div>
              </article>
            `;
          }).join('')}
        </div>
      `;
}
