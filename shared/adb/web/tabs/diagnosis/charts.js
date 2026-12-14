import { escapeHtml, icon } from '../../runtime.js';

export function formatRate(value) {
    if (value == null || !Number.isFinite(Number(value))) return '0 B/s';
    const num = Number(value);
    const units = ['B/s', 'KB/s', 'MB/s', 'GB/s'];
    let n = Math.abs(num), i = 0;
    while (n >= 1024 && i < units.length - 1) { n /= 1024; i++; }
    const sign = num < 0 ? '-' : '';
    return `${sign}${n.toFixed(i ? 1 : 0)} ${units[i]}`;
  }

export function formatBytes(value) {
    if (value == null || !Number.isFinite(Number(value))) return '0 B';
    const num = Number(value);
    const units = ['B', 'KB', 'MB', 'GB', 'TB'];
    let n = Math.abs(num), i = 0;
    while (n >= 1024 && i < units.length - 1) { n /= 1024; i++; }
    const sign = num < 0 ? '-' : '';
    return `${sign}${n.toFixed(i ? 1 : 0)} ${units[i]}`;
  }

export function renderSparklineSvg(data = [], maxVal = 100, dottedRatio = 0.5, color = 'var(--accent)') {
    const pointsData = (data.length === 1 ? [data[0], data[0]] : data).map(v => Number(v)).filter(Number.isFinite);
    if (pointsData.length < 2) {
      return `<svg class="stat-card-spark" viewBox="0 0 100 48" preserveAspectRatio="none"><line x1="0" y1="24" x2="100" y2="24" stroke="rgba(255,255,255,0.06)" stroke-width="1.5"/></svg>`;
    }
    const max = Math.max(maxVal || 1, ...pointsData);
    const min = Math.min(0, ...pointsData);
    const range = max - min || 1;
    const n = pointsData.length;
    const stepX = 100 / (n - 1);
    const pts = pointsData.map((v, i) => {
      const x = (i * stepX).toFixed(1);
      const norm = Math.max(0.02, Math.min(0.96, (v - min) / range));
      const y = (46 - norm * 42).toFixed(1);
      return `${x},${y}`;
    }).join(' ');

    const gradId = 'spk-' + Math.random().toString(36).slice(2, 7);
    const dottedLine = dottedRatio != null
      ? `<line x1="0" y1="${(46 - Math.max(0.05, Math.min(0.95, dottedRatio)) * 42).toFixed(1)}" x2="100" y2="${(46 - Math.max(0.05, Math.min(0.95, dottedRatio)) * 42).toFixed(1)}" stroke="${color}" stroke-opacity="0.4" stroke-dasharray="3,3" stroke-width="1.2"/>`
      : '';

    return `
      <svg class="stat-card-spark" viewBox="0 0 100 48" preserveAspectRatio="none" aria-hidden="true">
        <defs>
          <linearGradient id="${gradId}" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="${color}" stop-opacity="0.38"/>
            <stop offset="100%" stop-color="${color}" stop-opacity="0.02"/>
          </linearGradient>
        </defs>
        ${dottedLine}
        <polygon points="0,48 ${pts} 100,48" fill="url(#${gradId})"/>
        <polyline points="${pts}" fill="none" stroke="${color}" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" vector-effect="non-scaling-stroke"/>
      </svg>
    `;
  }

export function renderBigStatCard({ iconCode, title, heroVal, heroUnit = '', subtitle = '', leftStat = '', rightStat = '', data = [], maxVal = 100, dottedRatio = 0.5, color = 'var(--accent)' }) {
    const spark = renderSparklineSvg(data, maxVal, dottedRatio, color);
    return `
      <article class="sensors-stat-card">
        <div class="stat-card-title"><span class="icon">${icon(iconCode)}</span><span>${escapeHtml(title)}</span></div>
        <div class="stat-card-hero">
          <span class="stat-hero-val">${escapeHtml(heroVal)}</span>
          ${heroUnit ? `<span class="stat-hero-unit">${escapeHtml(heroUnit)}</span>` : ''}
        </div>
        <div class="stat-card-sub" title="${escapeHtml(subtitle)}">${escapeHtml(subtitle)}</div>
        <div class="stat-card-range">
          <span>${escapeHtml(leftStat)}</span>
          <span>${escapeHtml(rightStat)}</span>
        </div>
        <div class="stat-card-spark">${spark}</div>
      </article>
    `;
  }

export function renderDualNetworkSvg(txHistory = [], rxHistory = [], peakVal = 0, accentColor = 'var(--accent)') {
    const n = Math.max(txHistory.length, rxHistory.length);
    const h = 190, w = 600;
    if (n < 2) {
      return `<div class="chart-empty">Collecting network telemetry samples…</div>`;
    }
    const maxV = Math.max(peakVal || 0, ...txHistory, ...rxHistory, 1024);
    const stepX = (w - 24) / (n - 1);
    const yBase = h - 18;
    const yTop = 16;
    const graphH = yBase - yTop;

    const toPoints = (series) => series.map((v, i) => {
      const x = (12 + i * stepX).toFixed(1);
      const norm = Math.max(0.02, Math.min(0.94, (Number(v) || 0) / maxV));
      const y = (yBase - norm * graphH).toFixed(1);
      return `${x},${y}`;
    });

    const txPts = toPoints(txHistory);
    const rxPts = toPoints(rxHistory);

    const txPoly = txPts.join(' ');
    const rxPoly = rxPts.join(' ');

    const txArea = `12,${yBase} ${txPoly} ${12 + (txHistory.length - 1) * stepX},${yBase}`;
    const rxArea = `12,${yBase} ${rxPoly} ${12 + (rxHistory.length - 1) * stepX},${yBase}`;

    const gradTx = 'dnet-tx-' + Math.random().toString(36).slice(2, 7);
    const gradRx = 'dnet-rx-' + Math.random().toString(36).slice(2, 7);
    const yPeak = (yTop + graphH * 0.28).toFixed(1);

    return `
      <svg viewBox="0 0 ${w} ${h}" role="img" aria-label="Network throughput history" preserveAspectRatio="none" style="width:100%;height:${h}px;display:block;">
        <defs>
          <linearGradient id="${gradTx}" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="${accentColor}" stop-opacity="0.36"/>
            <stop offset="100%" stop-color="${accentColor}" stop-opacity="0.02"/>
          </linearGradient>
          <linearGradient id="${gradRx}" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="#38bdf8" stop-opacity="0.22"/>
            <stop offset="100%" stop-color="#38bdf8" stop-opacity="0.01"/>
          </linearGradient>
        </defs>
        <line x1="12" y1="${yBase}" x2="${w - 12}" y2="${yBase}" stroke="rgba(255,255,255,0.08)" stroke-width="1.2"/>
        <line x1="12" y1="${yPeak}" x2="${w - 12}" y2="${yPeak}" stroke="${accentColor}" stroke-opacity="0.5" stroke-dasharray="6,4" stroke-width="1.4"/>
        <polygon points="${rxArea}" fill="url(#${gradRx})"/>
        <polyline points="${rxPoly}" fill="none" stroke="#38bdf8" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/>
        <polygon points="${txArea}" fill="url(#${gradTx})"/>
        <polyline points="${txPoly}" fill="none" stroke="${accentColor}" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"/>
      </svg>
    `;
  }

export function renderSocketsChartSvg(tcpHistory = [], udpHistory = [], accentColor = 'var(--accent)') {
    const n = Math.max(tcpHistory.length, udpHistory.length);
    const h = 190, w = 450;
    if (n < 2) {
      return `<div class="chart-empty">Collecting socket telemetry…</div>`;
    }
    const maxV = Math.max(10, ...tcpHistory, ...udpHistory);
    const stepX = (w - 24) / (n - 1);
    const yBase = h - 18;
    const yTop = 16;
    const graphH = yBase - yTop;

    const toPoints = (series) => series.map((v, i) => {
      const x = (12 + i * stepX).toFixed(1);
      const norm = Math.max(0.04, Math.min(0.92, (Number(v) || 0) / maxV));
      const y = (yBase - norm * graphH).toFixed(1);
      return `${x},${y}`;
    });

    const tcpPts = toPoints(tcpHistory);
    const udpPts = toPoints(udpHistory);

    const tcpPoly = tcpPts.join(' ');
    const udpPoly = udpPts.join(' ');

    const tcpArea = `12,${yBase} ${tcpPoly} ${12 + (tcpHistory.length - 1) * stepX},${yBase}`;
    const gradTcp = 'sock-tcp-' + Math.random().toString(36).slice(2, 7);
    const yMid = (yTop + graphH * 0.45).toFixed(1);

    return `
      <svg viewBox="0 0 ${w} ${h}" role="img" aria-label="Sockets history" preserveAspectRatio="none" style="width:100%;height:${h}px;display:block;">
        <defs>
          <linearGradient id="${gradTcp}" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="${accentColor}" stop-opacity="0.36"/>
            <stop offset="100%" stop-color="${accentColor}" stop-opacity="0.02"/>
          </linearGradient>
        </defs>
        <line x1="12" y1="${yBase}" x2="${w - 12}" y2="${yBase}" stroke="rgba(255,255,255,0.08)" stroke-width="1.2"/>
        <line x1="12" y1="${yMid}" x2="${w - 12}" y2="${yMid}" stroke="${accentColor}" stroke-opacity="0.4" stroke-dasharray="5,4" stroke-width="1.4"/>
        <polygon points="${tcpArea}" fill="url(#${gradTcp})"/>
        <polyline points="${tcpPoly}" fill="none" stroke="${accentColor}" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"/>
        <polyline points="${udpPoly}" fill="none" stroke="#94a3b8" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round" stroke-dasharray="5,4"/>
      </svg>
    `;
  }

export function renderWaveformChartSvg({ title, series = [], height = 200, suffix = '%', benchmarkVal = null }) {
    const n = Math.max(...series.map(s => s.data?.length || 0));
    const w = 800, h = height;
    if (n < 2) {
      return `
        <section class="card sensors-waveform-card">
          <div class="card-head"><h2>${escapeHtml(title)}</h2><span class="subtle">Collecting samples · ${n}/2</span></div>
          <div class="waveform-chart-box"><div class="chart-empty">Waveform appears after two live samples.</div></div>
        </section>
      `;
    }
    const allValues = series.flatMap(s => s.data || []).map(Number).filter(Number.isFinite);
    let maxV = Math.max(...allValues, 1);
    let minV = suffix === ' °C' ? Math.floor(Math.min(...allValues) - 2) : Math.min(0, ...allValues);
    if (suffix === '%' && maxV < 100) maxV = 100;
    if (maxV === minV) maxV = minV + 1;
    const range = maxV - minV;

    const formatTick = (val) => {
      if (suffix === ' B/s') return formatRate(val);
      if (suffix === ' bytes') return formatBytes(val);
      if (suffix === ' °C') return `${Math.round(val)}°C`;
      if (suffix === '%') return `${Math.round(val)}%`;
      if (suffix === ' W') return `${val >= 10 ? Math.round(val) : val.toFixed(1)}W`;
      return `${Math.round(val)}${suffix}`;
    };

    const isLongUnit = suffix === ' B/s' || suffix === ' bytes' || suffix === ' B';
    const tickRatios = [1.0, 0.75, 0.5, 0.25, 0.0];
    const tickItems = tickRatios.map(ratio => {
      const v = minV + ratio * range;
      const txt = formatTick(v);
      return { ratio, txt };
    });

    const maxChars = Math.max(...tickItems.map(t => t.txt.length), 4);
    const neededLeft = Math.ceil(maxChars * 6.6 + 16);
    const xLeft = isLongUnit ? Math.max(88, neededLeft) : Math.max(56, neededLeft);
    const xRight = w - 12;
    const yBase = h - 18;
    const yTop = 16;
    const graphH = yBase - yTop;
    const stepX = (xRight - xLeft) / (n - 1);

    const yAxisTicks = tickItems.map(({ ratio, txt }) => {
      const y = yBase - ratio * graphH;
      return `<text x="${xLeft - 8}" y="${(y + 3.5).toFixed(1)}" text-anchor="end" fill="#64748b" font-size="10" font-family="ui-monospace, monospace" font-weight="600">${txt}</text>`;
    }).join('');

    const legend = series.map((s, idx) => `
      <span class="chart-legend-item">
        <i style="background:${s.color || 'var(--accent)'}"></i>
        ${escapeHtml(s.label)}
      </span>
    `).join('');

    const gridLines = [0.25, 0.5, 0.75, 1.0].map(ratio => {
      const y = (yBase - ratio * graphH).toFixed(1);
      return `<line x1="${xLeft}" y1="${y}" x2="${xRight}" y2="${y}" stroke="rgba(255,255,255,0.06)" stroke-dasharray="5,5" stroke-width="1"/>`;
    }).join('');

    const benchmarkLine = benchmarkVal != null
      ? `<line x1="${xLeft}" y1="${(yBase - Math.max(0.05, Math.min(0.95, (benchmarkVal - minV) / range)) * graphH).toFixed(1)}" x2="${xRight}" y2="${(yBase - Math.max(0.05, Math.min(0.95, (benchmarkVal - minV) / range)) * graphH).toFixed(1)}" stroke="var(--accent)" stroke-opacity="0.5" stroke-dasharray="6,4" stroke-width="1.4"/>`
      : '';

    const paths = series.map((s, idx) => {
      const d = s.data || [];
      const pts = d.map((v, i) => {
        const x = (xLeft + i * stepX).toFixed(1);
        const norm = Math.max(0.02, Math.min(0.98, ((Number(v) || 0) - minV) / range));
        const y = (yBase - norm * graphH).toFixed(1);
        return `${x},${y}`;
      });
      const poly = pts.join(' ');
      const area = `${xLeft},${yBase} ${poly} ${xLeft + (d.length - 1) * stepX},${yBase}`;
      const gradId = 'wf-grad-' + idx + '-' + Math.random().toString(36).slice(2, 6);
      return `
        <defs>
          <linearGradient id="${gradId}" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="${s.color || 'var(--accent)'}" stop-opacity="${s.fillOpacity ?? 0.32}"/>
            <stop offset="100%" stop-color="${s.color || 'var(--accent)'}" stop-opacity="0.01"/>
          </linearGradient>
        </defs>
        <polygon points="${area}" fill="url(#${gradId})"/>
        <polyline points="${poly}" fill="none" stroke="${s.color || 'var(--accent)'}" stroke-width="${s.strokeWidth || 2.5}" stroke-linecap="round" stroke-linejoin="round"/>
      `;
    }).join('');

    return `
      <section class="card sensors-waveform-card">
        <div class="card-head">
          <h2>${escapeHtml(title)}</h2>
          <div class="chart-legend">${legend}</div>
        </div>
        <div class="waveform-chart-box">
          <svg viewBox="0 0 ${w} ${h}" role="img" aria-label="${escapeHtml(title)}" preserveAspectRatio="none" style="width:100%;height:${h}px;display:block;overflow:visible;">
            <line x1="${xLeft}" y1="${yBase}" x2="${xRight}" y2="${yBase}" stroke="rgba(255,255,255,0.08)" stroke-width="1.2"/>
            ${yAxisTicks}
            ${gridLines}
            ${benchmarkLine}
            ${paths}
          </svg>
        </div>
        <div class="waveform-time-axis" style="padding-left: calc(6px + ${(xLeft / w * 100).toFixed(2)}%); padding-right: calc(6px + ${((w - xRight) / w * 100).toFixed(2)}%);">
          <span>60s ago</span>
          <span>45s</span>
          <span>30s</span>
          <span>15s</span>
          <span>Now</span>
        </div>
      </section>
    `;
  }

export function renderLivePowerWaveformSvg(data, currentWatts, height = 76) {
    const w = 400, h = height;
    const ptsCount = data.length || 1;
    const maxW = Math.max(25, ...data, currentWatts * 1.25);
    const minW = 0;
    const range = maxW - minW || 1;
    const yBase = h - 10;
    const yTop = 16;
    const graphH = yBase - yTop;
    const stepX = (w - 30) / Math.max(1, ptsCount - 1);

    const pts = data.map((v, i) => {
      const x = (15 + i * stepX).toFixed(1);
      const norm = Math.max(0.05, Math.min(0.95, (Number(v) - minW) / range));
      const y = (yBase - norm * graphH).toFixed(1);
      return { x: Number(x), y: Number(y) };
    });

    const poly = pts.map(p => `${p.x},${p.y}`).join(' ');
    const lastPt = pts.at(-1) || { x: w - 15, y: yBase - 0.5 * graphH };
    const area = `15,${yBase} ${poly} ${lastPt.x},${yBase}`;

    const gridLines = [0.33, 0.66].map(r => {
      const y = (yBase - r * graphH).toFixed(1);
      return `<line x1="15" y1="${y}" x2="${w - 15}" y2="${y}" stroke="rgba(255,255,255,0.06)" stroke-dasharray="4,4" stroke-width="1"/>`;
    }).join('');

    const pillX = Math.min(w - 75, Math.max(65, lastPt.x - 45));
    const pillY = Math.max(14, lastPt.y - 14);

    return `
      <div class="power-waveform-box">
        <svg viewBox="0 0 ${w} ${h}" role="img" aria-label="Power Draw Waveform" preserveAspectRatio="none" style="width:100%;height:${h}px;display:block;">
          <defs>
            <linearGradient id="power-wf-grad" x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stop-color="var(--accent)" stop-opacity="0.35"/>
              <stop offset="100%" stop-color="var(--accent)" stop-opacity="0.02"/>
            </linearGradient>
          </defs>
          ${gridLines}
          <line x1="15" y1="${yBase}" x2="${w - 15}" y2="${yBase}" stroke="rgba(255,255,255,0.08)" stroke-width="1.2"/>
          <polygon points="${area}" fill="url(#power-wf-grad)"/>
          <polyline points="${poly}" fill="none" stroke="var(--accent)" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"/>
          <rect x="${pillX - 40}" y="${pillY - 10}" width="82" height="18" rx="9" fill="#0b1322" stroke="var(--accent)" stroke-width="1.2" stroke-opacity="0.6"/>
          <text x="${pillX + 1}" y="${pillY + 2.5}" text-anchor="middle" fill="#f1f5f9" font-size="9" font-family="ui-monospace, monospace" font-weight="700" letter-spacing="0.4px">${currentWatts.toFixed(1)} W LOAD</text>
          <circle cx="${lastPt.x}" cy="${lastPt.y}" r="6" fill="var(--accent)" fill-opacity="0.25"/>
          <circle cx="${lastPt.x}" cy="${lastPt.y}" r="3" fill="#ffffff" stroke="var(--accent)" stroke-width="1.5"/>
        </svg>
      </div>
    `;
  }
