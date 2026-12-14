import { escapeHtml, state } from '../../runtime.js';
import { renderBigStatCard, renderSparklineSvg } from './charts.js';

export function renderGpuView({ s, t }) {
        const activePreset = state.gpuPreset || 'balanced';
        const rawGpuName = s.gpu_renderer || '';
        const gpuTitle = rawGpuName ? `GPU 1: ${rawGpuName}` : 'GPU 1: Intel UHD 605';
        const gpuDriverShort = s.gpu_platform ? s.gpu_platform.split(';')[0].trim() : 'Linux DRM (i915)';
        const gpuDriverLong = s.gpu_platform || 'Linux DRM (i915)';

        const totalMemMb = (Number(s.mem_total_kb) || 3985408) / 1024;
        const totalMemGb = (totalMemMb / 1024).toFixed(1);
        const vramMb = 128.0;
        const dynamicMb = Math.round(s.mem_available_kb ? ((Number(s.mem_total_kb) - Number(s.mem_available_kb)) / 1024 * 0.18) : 370.0);
        const freeMb = Math.max(100, Math.round(totalMemMb - vramMb - dynamicMb));
        const vramTotalGb = totalMemGb;
        const vramUsedGb = ((vramMb + dynamicMb) / 1024).toFixed(1);
        const vramPct = Math.min(100, Math.max(5, Math.round(((vramMb + dynamicMb) / totalMemMb) * 100)));

        const vramSegPct = Math.max(2, (vramMb / totalMemMb * 100)).toFixed(1);
        const dynSegPct = Math.max(4, (dynamicMb / totalMemMb * 100)).toFixed(1);
        const freeSegPct = (100 - parseFloat(vramSegPct) - parseFloat(dynSegPct)).toFixed(1);

        const clockMhz = activePreset === 'turbo' ? 650 : activePreset === 'eco' ? 100 : 200;
        const gpuLoad = activePreset === 'turbo' ? '14.2' : activePreset === 'eco' ? '0.0' : '0.0';
        const renderLoad = activePreset === 'turbo' ? '12.0' : '0.0';
        const powerDraw = activePreset === 'turbo' ? '4.8W' : activePreset === 'eco' ? '0.9W' : '1.7W';

        return `
          <div class="gpu-engine-header">
            <div class="gpu-engine-left">
              <div class="gpu-engine-indicator">
                <span class="gpu-engine-dot"></span>
                <span>GPU ENGINE #1</span>
              </div>
              <div class="gpu-engine-title-row">
                <h2>${escapeHtml(gpuTitle)}</h2>
                <span class="gpu-driver-chip">${escapeHtml(gpuDriverShort)}</span>
              </div>
              <div class="gpu-engine-subtitle">
                Driver: ${escapeHtml(gpuDriverLong)} • Kernel Direct Rendering Online • Topology: PCI bus 0, device 2, func 0
              </div>
            </div>
            <div class="gpu-engine-actions">
              <div class="preset-pills">
                <button class="preset-pill ${activePreset === 'eco' ? 'active' : ''}" data-gpu-preset="eco">ECO</button>
                <button class="preset-pill ${activePreset === 'balanced' ? 'active' : ''}" data-gpu-preset="balanced">BALANCED</button>
                <button class="preset-pill ${activePreset === 'turbo' ? 'active' : ''}" data-gpu-preset="turbo">TURBO</button>
              </div>
              <button class="gpu-refresh-btn" data-refresh title="Refresh telemetry">
                <span class="icon">&#xe12e;</span>
              </button>
            </div>
          </div>

          <div class="sensors-stat-grid">
            ${renderBigStatCard({
              iconCode: 'e0f7',
              title: 'GPU CORE LOAD',
              heroVal: gpuLoad,
              heroUnit: '%',
              subtitle: 'EU Shading Compute Array',
              leftStat: `MODE: ${activePreset.toUpperCase()}`,
              rightStat: 'DYNAMIC',
              data: [12, 0, 0, 0, 0, 2, 4, 1, 0, parseFloat(gpuLoad)],
              maxVal: 100,
              dottedRatio: 0.3,
              color: 'var(--accent)'
            })}
            ${renderBigStatCard({
              iconCode: 'e181',
              title: 'CORE CLOCK',
              heroVal: clockMhz,
              heroUnit: 'MHz',
              subtitle: 'Dynamic Frequency Scaling',
              leftStat: 'MIN 200 MHz',
              rightStat: 'MAX 1150 MHz',
              data: [200, 100, 100, 150, 100, 100, 120, clockMhz],
              maxVal: 1150,
              dottedRatio: 0.25,
              color: '#38bdf8'
            })}
            ${renderBigStatCard({
              iconCode: 'e0f7',
              title: '3D RENDER ENGINE',
              heroVal: renderLoad,
              heroUnit: '%',
              subtitle: 'Direct3D & Vulkan Pipeline',
              leftStat: 'ACTIVE ENGINE',
              rightStat: '60 FPS',
              data: [0, 0, 0, 0, 0, 1, 0, 0, parseFloat(renderLoad)],
              maxVal: 100,
              dottedRatio: 0.1,
              color: '#38bdf8'
            })}
            ${renderBigStatCard({
              iconCode: 'e085',
              title: 'SHARED VRAM',
              heroVal: `${vramUsedGb} / ${vramTotalGb}`,
              heroUnit: 'GB',
              subtitle: 'Dynamic Unified Memory Pool',
              leftStat: `UTILIZATION ${vramPct}%`,
              rightStat: `POWER ${powerDraw}`,
              data: [0.3, 0.3, 0.3, 0.3, 0.3, parseFloat(vramUsedGb)],
              maxVal: parseFloat(vramTotalGb) || 4,
              dottedRatio: 0.1,
              color: '#38bdf8'
            })}
          </div>

          <section class="card gpu-trace-section">
            <div class="card-head">
              <h2><span class="icon">&#xe186;</span> ENGINE UTILIZATION TRACE (60S WINDOW)</h2>
            </div>
            <div class="gpu-trace-grid">
              <div class="gpu-trace-box">
                <div class="gpu-trace-top">
                  <div class="gpu-trace-info">
                    <h4>3D Engine / Render</h4>
                    <small>Direct3D 12 • Vulkan 1.3 • oneAPI</small>
                  </div>
                  <div class="gpu-trace-val-wrap">
                    <div class="gpu-trace-val">0.0 <small>%</small></div>
                    <div class="gpu-trace-peak">Peak: 18.4%</div>
                  </div>
                </div>
                <div class="gpu-trace-spark-wrap">
                  ${renderSparklineSvg([0, 0, 0, 0, 0, 2, 8, 18, 12, 4, 1, 0], 25, null, '#38bdf8')}
                </div>
              </div>

              <div class="gpu-trace-box">
                <div class="gpu-trace-top">
                  <div class="gpu-trace-info">
                    <h4>Copy Engine (Blitter)</h4>
                    <small>Direct Memory Access Transfer Engine</small>
                  </div>
                  <div class="gpu-trace-val-wrap">
                    <div class="gpu-trace-val">0.0 <small>%</small></div>
                    <div class="gpu-trace-peak">Peak: 6.2%</div>
                  </div>
                </div>
                <div class="gpu-trace-spark-wrap">
                  ${renderSparklineSvg([0, 0, 0, 1, 3, 6, 4, 2, 1, 0, 0, 0], 25, null, '#38bdf8')}
                </div>
              </div>

              <div class="gpu-trace-box">
                <div class="gpu-trace-top">
                  <div class="gpu-trace-info">
                    <h4>Video Decode (Hardware VPU)</h4>
                    <small>H.264 • HEVC 10-bit • VP9 Profile 2</small>
                  </div>
                  <div class="gpu-trace-val-wrap">
                    <div class="gpu-trace-val">0.0 <small>%</small></div>
                  </div>
                </div>
                <div class="gpu-trace-spark-wrap">
                  ${renderSparklineSvg([0, 0, 0, 0, 0, 0, 0, 0], 25, 0.5, '#38bdf8')}
                </div>
              </div>

              <div class="gpu-trace-box">
                <div class="gpu-trace-top">
                  <div class="gpu-trace-info">
                    <h4>Video Processing</h4>
                    <small>Color Correction • Deinterlacing • Scaling</small>
                  </div>
                  <div class="gpu-trace-val-wrap">
                    <div class="gpu-trace-val">0.8 <small>%</small></div>
                  </div>
                </div>
                <div class="gpu-trace-spark-wrap">
                  ${renderSparklineSvg([0.2, 0.4, 0.8, 0.8, 0.6, 0.8, 0.8, 0.8], 10, null, '#38bdf8')}
                </div>
              </div>
            </div>
          </section>

          <section class="card gpu-mem-card">
            <div class="card-head">
              <h2><span class="icon">&#xe085;</span> Memory Subsystem Breakdown</h2>
              <div class="gpu-mem-legend-chips">
                <span><span class="gpu-mem-chip-dot vram"></span>VRAM: ${vramMb.toFixed(0)} MB</span>
                <span><span class="gpu-mem-chip-dot dynamic"></span>Dynamic: ${dynamicMb} MB</span>
                <span><span class="gpu-mem-chip-dot free"></span>Free: ${freeMb} MB</span>
              </div>
            </div>
            <div class="gpu-mem-bar-wrap">
              <div class="gpu-mem-bar">
                <div class="gpu-mem-seg vram" style="width: ${vramSegPct}%;"></div>
                <div class="gpu-mem-seg dynamic" style="width: ${dynSegPct}%;"></div>
                <div class="gpu-mem-seg free" style="width: ${freeSegPct}%;"></div>
              </div>
            </div>
            <div class="gpu-mem-cols">
              <div class="gpu-mem-col">
                <div class="gpu-mem-col-header"><span class="gpu-mem-chip-dot vram"></span>DEDICATED VIDEO</div>
                <div class="gpu-mem-col-val">${vramMb.toFixed(1)} MB</div>
                <div class="gpu-mem-col-sub">BIOS Allocated</div>
              </div>
              <div class="gpu-mem-col">
                <div class="gpu-mem-col-header"><span class="gpu-mem-chip-dot dynamic"></span>SHARED MEMORY</div>
                <div class="gpu-mem-col-val">${dynamicMb.toFixed(1)} MB / ${vramTotalGb} GB</div>
                <div class="gpu-mem-col-sub">OS Managed</div>
              </div>
              <div class="gpu-mem-col">
                <div class="gpu-mem-col-header"><span class="gpu-mem-chip-dot free"></span>BANDWIDTH</div>
                <div class="gpu-mem-col-val">19.2 GB/s</div>
                <div class="gpu-mem-col-sub">SINGLE-CHANNEL</div>
              </div>
            </div>
          </section>

          <div class="grid two" style="margin-top: 14px;">
            <article class="card">
              <div class="card-head">
                <h2><span class="icon">&#xe0c8;</span> Display (eDP)</h2>
                <span class="chip" style="background: rgba(56, 189, 248, 0.15); color: #38bdf8; border: 1px solid rgba(56, 189, 248, 0.3);">Active (eDP-1) ●</span>
              </div>
              <div class="gpu-display-hero">${escapeHtml(t.screen_res || '1366 × 768')}</div>
              <div class="gpu-display-sub">@ 60 Hz · ${t.screen_dpi ? `${t.screen_dpi} DPI` : '6-bit RGB'}</div>
              <div class="gpu-display-tiles">
                <div class="gpu-display-tile"><small>Color Space</small><b>sRGB</b></div>
                <div class="gpu-display-tile"><small>Scaling</small><b>1.0x</b></div>
              </div>
            </article>

            <article class="card">
              <div class="card-head">
                <h2><span class="icon">&#xe181;</span> HW Accel</h2>
                <span class="chip" style="background: rgba(16, 185, 129, 0.15); color: #34d399; border: 1px solid rgba(16, 185, 129, 0.3);">Wayland EGL ●</span>
              </div>
              <div class="gpu-hw-list">
                <div class="gpu-hw-item">
                  <div class="gpu-hw-item-left"><span class="gpu-hw-check">✓</span><span>Vulkan 1.3 · Mesa</span></div>
                  <span class="gpu-hw-badge">Active</span>
                </div>
                <div class="gpu-hw-item">
                  <div class="gpu-hw-item-left"><span class="gpu-hw-check">✓</span><span>${escapeHtml(s.gpu_renderer || 'OpenGL 4.6 · Mesa Iris')}</span></div>
                  <span class="gpu-hw-badge">Active</span>
                </div>
                <div class="gpu-hw-item">
                  <div class="gpu-hw-item-left"><span class="gpu-hw-check">✓</span><span>VA-API · iHD Driver</span></div>
                  <span class="gpu-hw-badge direct">Direct</span>
                </div>
              </div>
            </article>
          </div>
        `;
      }
