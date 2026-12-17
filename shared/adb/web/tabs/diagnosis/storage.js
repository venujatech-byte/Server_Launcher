import { empty, escapeHtml, icon } from '../../runtime.js';
import { formatBytes, formatRate, renderBigStatCard, renderWaveformChartSvg } from './charts.js';

export function renderStorageView({ s, t, latest, avg, readHist, peak, writeHist }) {
        const storageVolumes = [
          { name: 'Device storage', mount: '/data', total: Number(s.storage_internal_total_kb ?? (Number(t.storage_internal_total_gb) * 1024 * 1024)), free: Number(s.storage_internal_free_kb ?? (Number(t.storage_internal_free_gb) * 1024 * 1024)) },
          { name: 'Shared files', mount: '/storage/emulated/0', total: Number(s.storage_shared_total_kb ?? (Number(t.storage_sdcard_total_gb) * 1024 * 1024)), free: Number(s.storage_shared_free_kb ?? (Number(t.storage_sdcard_free_gb) * 1024 * 1024)) }
        ].filter((volume) => volume.total > 0 && Number.isFinite(volume.free));
        return `
          <section class="storage-snapshot">
            <div class="card-head"><div><h2>Device storage</h2><span class="subtle">Capacity reported by Android</span></div><span class="chip">${storageVolumes.length} locations</span></div>
            <div class="storage-volume-list">${storageVolumes.map((volume) => {
              const used = Math.max(0, volume.total - volume.free), pct = Math.max(0, Math.min(100, used / volume.total * 100));
              return `<article class="card storage-volume-row"><div class="storage-volume-icon" aria-hidden="true">${icon('e0c5')}</div><div class="storage-volume-copy"><div class="storage-volume-top"><b>${escapeHtml(volume.name)}</b><span>${(used / 1024 / 1024).toFixed(1)} GB used</span></div><small>${escapeHtml(volume.mount)}</small><div class="progress"><i style="width:${pct}%"></i></div><small>${(volume.free / 1024 / 1024).toFixed(1)} GB free of ${(volume.total / 1024 / 1024).toFixed(1)} GB</small></div></article>`;
            }).join('') || empty('Storage data unavailable', 'Android did not return filesystem capacity for /data or shared storage.')}</div>
          </section>
          <div class="sensors-stat-grid" style="margin-top:14px">
            ${renderBigStatCard({ iconCode: 'e042', title: 'READ RATE', heroVal: formatRate(Number(latest.diskReadRate) || 0), heroUnit: '', subtitle: 'Measured from Android block counters', leftStat: `AVG ${formatRate(avg(readHist))}`, rightStat: `PEAK ${formatRate(peak(readHist))}`, data: readHist, maxVal: Math.max(1024, ...readHist), dottedRatio: 0.3, color: 'var(--accent)' })}
            ${renderBigStatCard({ iconCode: 'e04a', title: 'WRITE RATE', heroVal: formatRate(Number(latest.diskWriteRate) || 0), heroUnit: '', subtitle: 'Measured from Android block counters', leftStat: `AVG ${formatRate(avg(writeHist))}`, rightStat: `PEAK ${formatRate(peak(writeHist))}`, data: writeHist, maxVal: Math.max(1024, ...writeHist), dottedRatio: 0.3, color: '#a78bfa' })}
          </div>
          ${renderWaveformChartSvg({ title: 'Disk Throughput · 60s Window', series: [{ label: 'Read Throughput', data: readHist, color: 'var(--accent)' }, { label: 'Write Throughput', data: writeHist, color: '#a78bfa' }], height: 200, suffix: ' B/s' })}
          ${s.disk_counters?.length ? `<section class="card"><div class="card-head"><h2>Android block devices</h2><span class="chip">${s.disk_counters.length} reported</span></div>
            <div class="storage-device-list">${s.disk_counters.map((device) => `<article class="storage-device-row"><b class="mono">${escapeHtml(device.name)}</b><span>Read ${formatBytes(Number(device.read_sectors) * 512)}</span><span>Written ${formatBytes(Number(device.written_sectors) * 512)}</span></article>`).join('')}</div>
          </section>` : ''}`;
      }
