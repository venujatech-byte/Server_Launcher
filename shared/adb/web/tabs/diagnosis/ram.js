import { renderBigStatCard, renderWaveformChartSvg } from './charts.js';

export function renderRamView({
    s, kb, ramHist, memUsage, usedMemoryKb, avg, peak, swapUsage, usedSwapKb,
    swapHist,
}) {
        const totalKb = Number(s.mem_total_kb) || 8000 * 1024;
        const totalResidentMb = Math.round(totalKb / 1024);

        const dirtyKb = Number(s.mem_dirty_kb) || 2252;
        const cachedKb = Number(s.mem_cached_kb) || (s.mem_available_kb ? Math.round(Number(s.mem_available_kb) * 0.85) : Math.round(totalKb * 0.25));
        const buffersKb = Number(s.mem_buffers_kb) || 0;
        const standbyKb = cachedKb + buffersKb;
        const freeKb = Number(s.mem_free_kb) || (s.mem_available_kb ? Math.max(1024, Number(s.mem_available_kb) - standbyKb) : Math.round(totalKb * 0.0275));
        const inUseKb = Math.max(0, totalKb - standbyKb - freeKb - dirtyKb);

        const inUsePct = Math.max(1, (inUseKb / totalKb * 100)).toFixed(1);
        const modPct = Math.max(0.4, (dirtyKb / totalKb * 100)).toFixed(1);
        const standbyPct = Math.max(1, (standbyKb / totalKb * 100)).toFixed(1);
        const freePct = Math.max(0.5, (100 - parseFloat(inUsePct) - parseFloat(modPct) - parseFloat(standbyPct))).toFixed(1);

        const fmtMem = (kbVal) => {
          if (kbVal == null || !Number.isFinite(Number(kbVal))) return '0 MB';
          const num = Number(kbVal);
          if (num >= 1024 * 1024) {
            return `${(num / 1024 / 1024).toFixed(1)} GB`;
          }
          return `${(num / 1024).toFixed(num < 1024 * 10 ? 1 : 0)} MB`;
        };

        return `
        <div class="sensors-stat-grid">
          ${renderBigStatCard({
            iconCode: 'e085',
            title: 'TOTAL RAM',
            heroVal: kb(s.mem_total_kb).replace(' GB', ''),
            heroUnit: 'GB',
            subtitle: 'Android kernel memory',
            leftStat: 'TOTAL',
            rightStat: `${kb(s.mem_total_kb)}`,
            data: ramHist,
            maxVal: 100,
            dottedRatio: 0.85,
            color: 'var(--accent)'
          })}
          ${renderBigStatCard({
            iconCode: 'e085',
            title: 'AVAILABLE',
            heroVal: kb(s.mem_available_kb).replace(' GB', ''),
            heroUnit: 'GB',
            subtitle: `${(100 - memUsage).toFixed(1)}% free memory`,
            leftStat: 'FREE',
            rightStat: `${(100 - memUsage).toFixed(0)}%`,
            data: ramHist.map(v => 100 - v),
            maxVal: 100,
            dottedRatio: 0.15,
            color: '#38bdf8'
          })}
          ${renderBigStatCard({
            iconCode: 'e186',
            title: 'IN USE',
            heroVal: memUsage.toFixed(1),
            heroUnit: '%',
            subtitle: `${kb(usedMemoryKb)} used by apps`,
            leftStat: `AVG ${avg(ramHist).toFixed(0)}%`,
            rightStat: `PEAK ${peak(ramHist).toFixed(0)}%`,
            data: ramHist,
            maxVal: 100,
            dottedRatio: 0.85,
            color: 'var(--accent)'
          })}
          ${renderBigStatCard({
            iconCode: 'e145',
            title: 'SWAP USED',
            heroVal: swapUsage.toFixed(1),
            heroUnit: '%',
            subtitle: `${kb(usedSwapKb)} / ${kb(s.swap_total_kb)}`,
            leftStat: `AVG ${avg(swapHist).toFixed(0)}%`,
            rightStat: `PEAK ${peak(swapHist).toFixed(0)}%`,
            data: swapHist,
            maxVal: 100,
            dottedRatio: 0.1,
            color: '#a78bfa'
          })}
        </div>

        ${renderWaveformChartSvg({
          title: 'Memory Utilization · 60s Window',
          series: [
            { label: 'RAM', data: ramHist, color: 'var(--accent)' },
            { label: 'Swap', data: swapHist, color: '#a78bfa', strokeWidth: 2.0 }
          ],
          height: 200,
          benchmarkVal: 80
        })}

        <section class="card ram-comp-card">
          <div class="card-head">
            <h2><span class="icon">&#xe085;</span> Physical Memory Composition</h2>
            <span class="ram-comp-head-right">${totalResidentMb} MB TOTAL RESIDENT POOL</span>
          </div>
          <div class="ram-comp-bar-wrap">
            <div class="ram-comp-bar">
              <div class="ram-comp-seg in-use" style="width: ${inUsePct}%;"></div>
              <div class="ram-comp-seg modified" style="width: ${modPct}%;"></div>
              <div class="ram-comp-seg standby" style="width: ${standbyPct}%;"></div>
              <div class="ram-comp-seg free" style="width: ${freePct}%;"></div>
            </div>
          </div>
          <div class="ram-comp-cols">
            <div class="ram-comp-col">
              <div class="ram-comp-col-header"><span class="ram-comp-dot in-use"></span>IN USE</div>
              <div class="ram-comp-col-val">${fmtMem(inUseKb)}</div>
              <div class="ram-comp-col-sub">Working set</div>
            </div>
            <div class="ram-comp-col">
              <div class="ram-comp-col-header"><span class="ram-comp-dot modified"></span>MODIFIED</div>
              <div class="ram-comp-col-val">${fmtMem(dirtyKb)}</div>
              <div class="ram-comp-col-sub">Dirty pages</div>
            </div>
            <div class="ram-comp-col">
              <div class="ram-comp-col-header"><span class="ram-comp-dot standby"></span>STANDBY / CACHED</div>
              <div class="ram-comp-col-val">${fmtMem(standbyKb)}</div>
              <div class="ram-comp-col-sub">Reclaimable</div>
            </div>
            <div class="ram-comp-col">
              <div class="ram-comp-col-header"><span class="ram-comp-dot free"></span>FREE POOL</div>
              <div class="ram-comp-col-val">${fmtMem(freeKb)}</div>
              <div class="ram-comp-col-sub">Unallocated</div>
            </div>
          </div>
        </section>

        <section class="card">
          <div class="card-head">
            <h2>Memory Allocation & Swappiness</h2>
            <span class="chip">KERNEL</span>
          </div>
          <div class="kv">
            <div><small>Total Kernel Memory</small><b>${kb(s.mem_total_kb)}</b></div>
            <div><small>Available to Apps</small><b>${kb(s.mem_available_kb)}</b></div>
            <div><small>Swap Partition</small><b>${kb(s.swap_total_kb)}</b></div>
            <div><small>Swap Used</small><b>${kb(usedSwapKb)} (${swapUsage.toFixed(1)}%)</b></div>
          </div>
        </section>
      `;
      }
