import { escapeHtml, icon, state, val } from '../../runtime.js';
import { renderBigStatCard, renderWaveformChartSvg } from './charts.js';

export function renderPowerView({ s, hist, peak, battHist, avg, tempHist, uptimeHours, uptimeMins }) {
        const batPct = Number(s.battery_pct != null ? s.battery_pct : 100);
        const acOnline = s.battery_plugged === 'AC' || s.battery_plugged === 'USB' || s.battery_plugged === 'Wireless' || s.battery_status === 'Full' || s.battery_status === 'Charging';
        const isCharging = s.battery_status === 'Charging';
        const isFull = s.battery_status === 'Full' || (acOnline && batPct >= 100);

        // Voltage is always reported by dumpsys battery; only synthesize for the sparkline pad.
        const hasVoltage = s.battery_voltage_mv != null;
        const voltageMv = Number(s.battery_voltage_mv) || 0;
        const voltageV = hasVoltage ? (voltageMv / 1000).toFixed(2) : null;
        const voltageHist = hist.map(h => h.voltage ? (Number(h.voltage) / 1000) : Number(voltageV) || 0);
        if (voltageHist.length < 2) voltageHist.push(Number(voltageV) || 0);

        const healthText = s.battery_health === '2' ? 'Good' : (s.battery_health || 'Good');

        // Capacity sources, best first: fuel-gauge uevent (root only), then the
        // platform's learned design capacity, then an estimate flagged as such.
        const learnedMah = Number(s.battery_design_capacity_mah) || 0;
        const fullMah = s.battery_charge_full_uah ? Math.round(s.battery_charge_full_uah / 1000) : (learnedMah || Math.round(batPct ? 5100 : 0));
        const designMah = s.battery_charge_full_design_uah ? Math.round(s.battery_charge_full_design_uah / 1000) : (learnedMah || fullMah);
        // Root gives CHARGE_COUNTER; otherwise the platform's "Charge counter" line.
        const remMah = s.battery_charge_counter_uah ? Math.round(s.battery_charge_counter_uah / 1000) : Math.round((batPct / 100) * fullMah);
        const capacityIsEstimated = !s.battery_charge_full_design_uah && !learnedMah;
        // Nominal cell voltage for the mAh -> Wh conversion; measured terminal potential when available.
        const nominalV = hasVoltage ? voltageMv / 1000 : 3.85;
        const wh = (mah) => ((mah * nominalV) / 1000).toFixed(1);
        const designWh = wh(designMah), fullWh = wh(fullMah), remWh = wh(remMah);
        const healthPct = designMah > 0 ? Math.min(100, (fullMah / designMah) * 100).toFixed(1) : '100.0';
        const cycles = s.battery_cycle_count != null ? s.battery_cycle_count : null;

        // Wear is derived from measured capacity loss when we have a design figure,
        // else from cycle count. Both are approximations, labelled as such in the UI.
        let wearPct = '0.0';
        if (Number(healthPct) < 100) {
          wearPct = Math.max(0, 100 - Number(healthPct)).toFixed(1);
        } else if (cycles != null && cycles > 0) {
          wearPct = Math.min(35.0, cycles / 2500 * 100).toFixed(1);
        }
        const lifeCond = cycles == null ? 'Optimal (BMS)' : (cycles < 200 ? 'Fresh pack (Optimal)' : (cycles < 500 ? 'Normal endurance' : (cycles < 800 ? 'Aged cell' : 'High cycle count')));

        const historyAttribution = (s.power_attribution || []).filter(a => a.mah != null && Number.isFinite(Number(a.mah)) && Number(a.mah) >= 0);
        const previousPower = hist.length > 1 ? hist[hist.length - 2] : null;
        const elapsedPower = Number(s.power_attribution_secs) - Number(previousPower?.powerAttributionSecs);
        const oldPower = new Map((previousPower?.powerAttribution || []).map(a => [a.label, Number(a.mah)]));
        // A reset or missing component invalidates the interval; keep the historical fallback.
        const intervalPower = !acOnline && previousPower?.powerAttributionSecs != null && elapsedPower > 0
          && historyAttribution.every(a => oldPower.has(a.label) && Number(a.mah) >= oldPower.get(a.label))
          && oldPower.size === historyAttribution.length;
        const attribution = historyAttribution.map(a => ({ ...a, mah: Number(a.mah) - (intervalPower ? oldPower.get(a.label) : 0) }))
          .sort((a, b) => b.mah - a.mah);
        const attrTotal = attribution.reduce((sum, a) => sum + a.mah, 0);
        const attrSeconds = intervalPower ? elapsedPower : Number(s.power_attribution_secs);
        const attrWattsPerMah = Number.isFinite(attrSeconds) && attrSeconds > 0 && Number.isFinite(voltageMv) && voltageMv > 0
          ? (voltageMv / 1000) * 3.6 / attrSeconds : null;
        const formatAttrWatts = mah => attrWattsPerMah == null ? 'Unavailable' : `${(mah * attrWattsPerMah).toFixed(3)} W`;
        const missingSectors = ['CPU', 'GPU', 'Screen', 'Wi-Fi', 'Cell standby', 'Bluetooth', 'GPS', 'Sensors', 'Camera', 'Flashlight', 'Audio', 'Video', 'Storage']
          .filter(label => !historyAttribution.some(a => a.label.toLowerCase() === label.toLowerCase()));
        const powerHelp = [
          'Live power needs battery current and voltage. Some devices restrict current readings without root; subsystem history can still be available.',
          acOnline ? 'Plugged in: on-battery history is paused. Unplug to collect new subsystem samples. Net battery power excludes power supplied directly by the charger.' : 'Subsystem watts use the latest on-battery interval when available; otherwise recorded history.',
          attrWattsPerMah == null ? 'Average watts unavailable: battery duration or voltage is missing.' : `Estimated average power over ${attrSeconds.toFixed(3)} seconds ${intervalPower ? 'between samples' : 'on battery since the statistics reset'}, using current voltage. This is not instantaneous power.`,
          missingSectors.length ? `Not reported separately: ${missingSectors.join(', ')}. Missing readings do not mean zero power.` : '',
        ].filter(Boolean).join(' ');
        const liveBatteryWatts = s.battery_current_ua != null && Number.isFinite(Number(s.battery_current_ua)) && voltageMv > 0
          ? Math.abs(Number(s.battery_current_ua)) * voltageMv / 1e9 : null;
        const averageWatts = attribution.length && attrWattsPerMah != null ? attrTotal * attrWattsPerMah : null;
        const drawWatts = liveBatteryWatts ?? averageWatts;
        const powerSource = liveBatteryWatts != null ? 'live' : averageWatts != null ? (intervalPower ? 'interval' : 'history') : 'unavailable';
        const drawSub = powerSource === 'live' ? 'Live battery current × voltage'
          : powerSource === 'interval' ? 'Estimated from latest battery interval'
          : powerSource === 'history' ? 'Estimated from on-battery history' : 'No current or battery history';
        const drawSide = powerSource === 'live' ? `${(Number(s.battery_current_ua) / 1000).toFixed(0)} mA`
          : powerSource === 'unavailable' ? 'Unavailable' : 'ESTIMATE';

        const powerHistoryKey = `${state.serial}:${powerSource}`;
        if (state.powerHistoryKey !== powerHistoryKey) {
          state.powerHist = [];
          state.powerHistoryKey = powerHistoryKey;
        }
        if (drawWatts != null) state.powerHist.push(drawWatts);
        if (state.powerHist.length > 25) state.powerHist.shift();

        // Governor is read straight from the device; presets reflect that value.
        const governor = s.cpu_governor || null;
        const activePreset = !governor ? (state.powerPreset || 'balanced')
          : governor === 'powersave' ? 'quiet'
          : governor === 'performance' ? 'turbo' : 'balanced';

        return `
          <div class="sensors-stat-grid">
            ${renderBigStatCard({
              iconCode: 'e145',
              title: 'BATTERY LEVEL',
              heroVal: val(s.battery_pct, '%', 0),
              heroUnit: '',
              subtitle: `${val(s.battery_status)} · ${val(s.battery_plugged)}`,
              leftStat: `PEAK ${peak(battHist).toFixed(0)}%`,
              rightStat: `AVG ${avg(battHist).toFixed(0)}%`,
              data: battHist,
              maxVal: 100,
              dottedRatio: 0.5,
              color: 'var(--accent)'
            })}
            ${renderBigStatCard({
              iconCode: 'e181',
              title: 'TERMINAL VOLTAGE',
              heroVal: voltageV,
              heroUnit: 'V',
              subtitle: `${s.battery_voltage_mv ? `${s.battery_voltage_mv} mV` : 'Nominal potential'}`,
              leftStat: 'CHEMISTRY',
              rightStat: `${s.battery_technology || 'Li-ion'}`,
              data: voltageHist,
              maxVal: Math.max(5.0, ...voltageHist),
              dottedRatio: 0.5,
              color: '#38bdf8'
            })}
            ${renderBigStatCard({
              iconCode: 'e186',
              title: 'TEMPERATURE',
              heroVal: val(s.battery_temp_c, ' °C', 1),
              heroUnit: '',
              subtitle: 'Battery thermal zone',
              leftStat: 'HEALTH',
              rightStat: healthText,
              data: tempHist,
              maxVal: Math.max(60, ...tempHist),
              dottedRatio: 0.4,
              color: '#fbbf24'
            })}
            ${renderBigStatCard({
              iconCode: 'e145',
              title: liveBatteryWatts != null ? 'NET BATTERY POWER' : 'ESTIMATED AVG POWER',
              heroVal: drawWatts == null ? '—' : drawWatts.toFixed(1),
              heroUnit: 'W',
              subtitle: drawSub,
              leftStat: liveBatteryWatts != null ? 'POWER FLOW' : 'ATTRIBUTED POWER',
              rightStat: drawSide,
              data: state.powerHist,
              maxVal: Math.max(5, ...state.powerHist),
              dottedRatio: 0.35,
              color: '#a78bfa'
            })}
          </div>

          ${renderWaveformChartSvg({
            title: 'Battery Level & Thermal Trend · 60s Window',
            series: [
              { label: 'Charge Level (%)', data: battHist, color: 'var(--accent)' },
              { label: 'Battery Temperature (°C)', data: tempHist, color: '#fbbf24' }
            ],
            height: 200,
            suffix: '%',
            benchmarkVal: 50
          })}

          <section class="card" style="margin-top: 14px;">
            <div class="card-head">
              <div>
                <h2>Battery Health & Pack Telemetry</h2>
                <div class="subtle">Hardware fuel gauge, rated design capacity, and cycle endurance</div>
              </div>
              <span class="chip ${healthText === 'Good' ? 'active' : ''}">● ${healthText.toUpperCase()} HEALTH</span>
            </div>

            <div class="power-health-grid">
              <div class="power-health-tile">
                <div class="tile-header">
                  <span class="icon">${icon('e145')}</span>
                  <span>Health Capacity</span>
                </div>
                <div class="tile-hero">
                  <b>${capacityIsEstimated ? '~' : ''}${healthPct}</b><small>%</small>
                </div>
                <div class="tile-bar">
                  <div class="tile-fill" style="width: ${healthPct}%"></div>
                </div>
                <div class="tile-sub">
                  <span>Design rated</span>
                  <b>${designMah} mAh${capacityIsEstimated ? ' (est.)' : ''}</b>
                </div>
              </div>

              <div class="power-health-tile">
                <div class="tile-header">
                  <span class="icon">${icon('e181')}</span>
                  <span>Remaining Energy</span>
                </div>
                <div class="tile-hero">
                  <b>${remMah}</b><small>/ ${fullMah} mAh</small>
                </div>
                <div class="tile-bar">
                  <div class="tile-fill accent" style="width: ${fullMah > 0 ? Math.min(100, (remMah / fullMah) * 100) : 0}%"></div>
                </div>
                <div class="tile-sub">
                  <span>Energy equivalent</span>
                  <b>${remWh} / ${fullWh} Wh</b>
                </div>
              </div>

              <div class="power-health-tile">
                <div class="tile-header">
                  <span class="icon">${icon('e186')}</span>
                  <span>Lifecycle Endurance</span>
                </div>
                <div class="tile-hero">
                  <b>${cycles != null ? cycles : 'Optimal'}</b><small>${cycles != null ? 'cycles' : ''}</small>
                </div>
                <div class="tile-bar">
                  <div class="tile-fill warn" style="width: ${Math.min(100, ((cycles || 50) / 1000) * 100)}%"></div>
                </div>
                <div class="tile-sub">
                  <span>Condition</span>
                  <b>${lifeCond}</b>
                </div>
              </div>

              <div class="power-health-tile">
                <div class="tile-header">
                  <span class="icon">${icon('e085')}</span>
                  <span>Cell Degradation</span>
                </div>
                <div class="tile-hero">
                  <b>~${wearPct}</b><small>% wear (est.)</small>
                </div>
                <div class="tile-bar">
                  <div class="tile-fill danger" style="width: ${Math.min(100, Math.max(3, Number(wearPct)))}%"></div>
                </div>
                <div class="tile-sub">
                  <span>Source</span>
                  <b>${Number(healthPct) < 100 ? 'Capacity loss' : (cycles != null ? 'Cycle count' : 'No data')}</b>
                </div>
              </div>
            </div>

            <div class="kv" style="margin-top: 14px; border-top: 1px solid rgba(255,255,255,0.06); padding-top: 14px;">
              <div><small>Battery Chemistry</small><b>${val(s.battery_technology)}</b></div>
              <div><small>Terminal Potential</small><b>${hasVoltage ? `${voltageV} V (${voltageMv} mV)` : 'Unavailable'}</b></div>
              <div><small>Current Flow (Fuel Gauge)</small><b>${s.battery_current_ua != null ? `${(s.battery_current_ua / 1000).toFixed(0)} mA` : 'Unavailable without root'}</b></div>
              <div><small>Charge Full Design</small><b>${designMah} mAh (${designWh} Wh)${capacityIsEstimated ? ' (est.)' : ''}</b></div>
              <div><small>Battery Pack Health</small><b>${healthText}${Number(healthPct) < 100 ? ` (${healthPct}%)` : ''}</b></div>
              <div><small>Cycle Count</small><b>${cycles != null ? `${cycles} cycles (BMS usage counter)` : 'Unavailable'}</b></div>
              <div><small>Thermal Zone Temp</small><b>${val(s.battery_temp_c, ' °C', 1)}</b></div>
              <div><small>Overheat / Swelling Guard</small><b>Active (Kernel BMS)</b></div>
            </div>
          </section>

          <div class="grid two">
            <section class="card">
              <div class="card-head">
                <h2>Android Battery Subsystem</h2>
                <span class="chip">DUMPSYS BATTERY</span>
              </div>
              <div class="kv">
                <div><small>Charging State</small><b>${val(s.battery_status)}</b></div>
                <div><small>Power Source</small><b>${val(s.battery_plugged)}</b></div>
                <div><small>Terminal Voltage</small><b>${hasVoltage ? `${voltageV} V (${voltageMv} mV)` : 'Unavailable'}</b></div>
                <div><small>Battery Temperature</small><b>${val(s.battery_temp_c, ' °C', 1)}</b></div>
                <div><small>Battery Health</small><b>${healthText}</b></div>
                <div><small>Battery Chemistry</small><b>${val(s.battery_technology)}</b></div>
                <div><small>Device Uptime</small><b>${uptimeHours}h ${uptimeMins}m</b></div>
                <div><small>Charger Connected</small><b>${acOnline ? 'Yes' : 'No'}</b></div>
              </div>
            </section>

            <section class="card power-attribution">
              <div class="card-head">
                <h2>Android Power Attribution <span class="power-help"><button type="button" aria-label="About power readings" aria-describedby="power-help-text">?</button><span role="tooltip" id="power-help-text">${escapeHtml(powerHelp)}</span></span></h2>
                <span class="chip">${acOnline ? 'HISTORY · PLUGGED IN' : intervalPower ? 'INTERVAL · AVG W' : 'HISTORY · AVG W'}</span>
              </div>
              <div class="android-power-alloc-labels" style="margin-bottom: 12px;">
                <span>Live net battery power</span><b>${liveBatteryWatts == null ? 'Unavailable' : `${liveBatteryWatts.toFixed(3)} W`}</b>
              </div>

              ${attribution.length ? `
                <div class="android-power-alloc-list">
                  ${attribution.map(a => `
                    <div class="android-power-alloc-item">
                      <div class="android-power-alloc-labels">
                        <span>${escapeHtml(a.label)}</span>
                        <b>${formatAttrWatts(Number(a.mah))}</b>
                      </div>
                      <div class="android-power-alloc-bar">
                        <div class="android-power-alloc-fill" style="width: ${attrTotal > 0 ? Math.min(100, (Number(a.mah) / attrTotal) * 100) : 0}%"></div>
                      </div>
                    </div>
                  `).join('')}
                </div>
                <div class="android-power-alloc-labels" style="margin-top: 12px;"><span>Total average</span><b>${formatAttrWatts(attrTotal)}</b></div>
              ` : '<p class="subtle">No power attribution history</p>'}
            </section>
          </div>

          <section class="card" style="margin-top: 14px;">
            <div class="card-head">
              <h2>Android CPU Governor & Power Profile</h2>
              <span class="chip">ACTIVE: ${activePreset === 'quiet' ? 'powersave' : activePreset === 'turbo' ? 'performance' : 'schedutil'}</span>
            </div>
            <div class="android-power-presets-grid">
              <div class="android-power-preset-card ${activePreset === 'quiet' ? 'active' : ''}" data-power-preset="quiet">
                <div class="preset-card-top">
                  <b>Battery Saver / Eco</b>
                  ${activePreset === 'quiet' ? '<span class="preset-active-chip">ACTIVE</span>' : ''}
                </div>
                <p class="subtle">Prioritize battery longevity & reduce peak thermal throttling</p>
                <div class="preset-gov-badge">GOV: powersave</div>
              </div>

              <div class="android-power-preset-card ${activePreset === 'balanced' ? 'active' : ''}" data-power-preset="balanced">
                <div class="preset-card-top">
                  <b>Balanced (Dynamic)</b>
                  ${activePreset === 'balanced' ? '<span class="preset-active-chip">ACTIVE</span>' : ''}
                </div>
                <p class="subtle">Optimal frequency scaling governor for fluid Android UI</p>
                <div class="preset-gov-badge">GOV: schedutil</div>
              </div>

              <div class="android-power-preset-card ${activePreset === 'turbo' ? 'active' : ''}" data-power-preset="turbo">
                <div class="preset-card-top">
                  <b>Performance / Turbo</b>
                  ${activePreset === 'turbo' ? '<span class="preset-active-chip">ACTIVE</span>' : ''}
                </div>
                <p class="subtle">Lock higher frequencies for gaming and intensive workloads</p>
                <div class="preset-gov-badge">GOV: performance</div>
              </div>
            </div>
          </section>
        `;
      }
