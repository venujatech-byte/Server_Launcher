import { $, action, escapeHtml, icon, state, toast } from '../../runtime.js';

export function tweaksPanel(t) {
      return `
        <div class="tool-grid">
          <div class="tool-panel">
            <div class="tool-panel-head">
              <span class="tool-panel-title">${icon("e14f")} Display Density (DPI)</span>
              <span class="chip mono">Current: ${escapeHtml(t.screen_dpi || 'Stock')}</span>
            </div>
            <p class="tool-panel-desc">Adjust UI scaling and density live via WindowManager without requiring a reboot.</p>
            <div class="preset-pills" style="margin-bottom:6px;">
              <span style="font-size:11px; color:#64748b; align-self:center;">Presets:</span>
              <button class="preset-pill" data-dpi-val="320">320 (Compact)</button>
              <button class="preset-pill" data-dpi-val="360">360 (Small)</button>
              <button class="preset-pill" data-dpi-val="400">400 (Default)</button>
              <button class="preset-pill" data-dpi-val="440">440 (Large)</button>
              <button class="preset-pill" data-dpi-val="560">560 (Tablet)</button>
            </div>
            <div class="tool-action-row">
              <input id="custom-dpi-input" class="input mono" placeholder="Enter DPI (e.g. 380)" value="${escapeHtml(state.customDensityVal)}">
              <button class="button primary" id="apply-dpi-btn">Apply DPI</button>
              <button class="button tonal" id="reset-dpi-btn">Reset</button>
            </div>
          </div>

          <div class="tool-panel">
            <div class="tool-panel-head">
              <span class="tool-panel-title">${icon("e145")} Snappy Animation Scales</span>
            </div>
            <p class="tool-panel-desc">Speed up window animations, transitions, and animator durations across the entire system UI.</p>
            <div class="preset-pills" style="margin-bottom:10px;">
              <button class="preset-pill ${state.customAnimScale === '0.25' ? 'active' : ''}" data-anim-val="0.25">0.25x (Lightning)</button>
              <button class="preset-pill ${state.customAnimScale === '0.5' ? 'active' : ''}" data-anim-val="0.5">0.5x (Snappy)</button>
              <button class="preset-pill ${state.customAnimScale === '1.0' ? 'active' : ''}" data-anim-val="1.0">1.0x (Stock)</button>
              <button class="preset-pill ${state.customAnimScale === '0.0' ? 'active' : ''}" data-anim-val="0.0">0.0x (Instant / Off)</button>
            </div>
            <button class="button tonal" id="apply-fast-anim-btn">${icon("e145")} Set 0.5x Snappy Speed</button>
          </div>

          <div class="tool-panel" style="grid-column: 1 / -1;">
            <div class="tool-panel-head">
              <span class="tool-panel-title">${icon("e0cc")} Screen Resolution (WindowManager)</span>
              <span class="chip mono">Native: ${escapeHtml(t.screen_res || 'Default')}</span>
            </div>
            <p class="tool-panel-desc">Force custom render resolutions for gaming, battery optimization, or performance testing.</p>
            <div class="preset-pills" style="margin-bottom:8px;">
              <button class="preset-pill" data-res-val="1080x2400">1080x2400 (FHD+)</button>
              <button class="preset-pill" data-res-val="1440x3200">1440x3200 (QHD+)</button>
              <button class="preset-pill" data-res-val="720x1600">720x1600 (HD+ 720p)</button>
              <button class="preset-pill" data-res-val="reset">Reset Native</button>
            </div>
            <div class="tool-action-row" style="max-width:480px;">
              <input id="custom-res-input" class="input mono" placeholder="1080x2400 or reset">
              <button class="button primary" id="apply-res-btn">Set Resolution</button>
            </div>
          </div>
        </div>
      `;
}

export function bindTweaks(renderFirmware) {
    document.querySelectorAll('[data-dpi-val]').forEach(btn => {
      btn.onclick = () => {
        const input = $('#custom-dpi-input');
        if (input) input.value = btn.dataset.dpiVal;
      };
    });

    const applyDpiBtn = $('#apply-dpi-btn');
    if (applyDpiBtn) {
      applyDpiBtn.onclick = async () => {
        const val = $('#custom-dpi-input').value.trim();
        if (!val) return;
        state.customDensityVal = val;
        try {
          await action('set_density', val);
          toast(`Display density set to ${val} DPI`);
        } catch (err) { toast(String(err), true); }
      };
    }

    const resetDpiBtn = $('#reset-dpi-btn');
    if (resetDpiBtn) {
      resetDpiBtn.onclick = async () => {
        try {
          await action('set_density', 'reset');
          toast('Display density reset to default stock value');
        } catch (err) { toast(String(err), true); }
      };
    }

    document.querySelectorAll('[data-anim-val]').forEach(btn => {
      btn.onclick = async () => {
        const scale = btn.dataset.animVal;
        state.customAnimScale = scale;
        try {
          await action('set_animations', scale);
          toast(`Animation scales set to ${scale}x`);
          renderFirmware();
        } catch (err) { toast(String(err), true); }
      };
    });

    const applyFastAnimBtn = $('#apply-fast-anim-btn');
    if (applyFastAnimBtn) {
      applyFastAnimBtn.onclick = async () => {
        state.customAnimScale = '0.5';
        try {
          await action('set_animations', '0.5');
          toast('Applied 0.5x snappy animation scales');
          renderFirmware();
        } catch (err) { toast(String(err), true); }
      };
    }

    document.querySelectorAll('[data-res-val]').forEach(btn => {
      btn.onclick = () => {
        const input = $('#custom-res-input');
        if (input) input.value = btn.dataset.resVal;
      };
    });

    const applyResBtn = $('#apply-res-btn');
    if (applyResBtn) {
      applyResBtn.onclick = async () => {
        const v = $('#custom-res-input').value.trim();
        if (!v) return;
        try {
          if (v === 'reset') {
            await action('shell', 'wm size reset');
            toast('Screen resolution reset to native');
          } else {
            await action('shell', `wm size ${v}`);
            toast(`Screen resolution set to ${v}`);
          }
        } catch (err) { toast(String(err), true); }
      };
    }
}
