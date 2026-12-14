import { empty, escapeHtml, icon } from '../../runtime.js';
import { formatBytes, formatRate, renderSparklineSvg } from './charts.js';

export function renderCellularView({ s, network, latest, hist }) {
        const simSlots = Array.isArray(s.sim_slots) ? s.sim_slots : [];
        const slots = [1, 2].map((slot) => simSlots.find((sim) => Number(sim.slot) === slot) || (slot === 1 && !simSlots.length ? {
          slot, operator: s.sim_operator || s.cellular_operator, state: s.sim_state, network_type: s.cellular_network_type,
          numeric: s.cellular_numeric, country: s.cellular_country
        } : { slot }));
        const mobileIfaces = network.filter((iface) => /^(rmnet|ccmni|wwan|pdp)/i.test(iface.name));
        const mobileRx = mobileIfaces.reduce((sum, iface) => sum + (Number(iface.rx_bytes) || 0), 0);
        const mobileTx = mobileIfaces.reduce((sum, iface) => sum + (Number(iface.tx_bytes) || 0), 0);
        const mobileRxRate = Number(latest.mobileRxRate) || 0, mobileTxRate = Number(latest.mobileTxRate) || 0;
        const escapeOr = (value) => value && value !== 'unknown' && value !== 'Unknown' ? escapeHtml(value) : 'Unavailable';
        const simCard = (sim) => {
          const present = /ready|loaded|locked/i.test(sim.state || '');
          const carrier = sim.operator || (present ? 'Carrier available' : 'No SIM detected');
          return `<article class="card cellular-sim-card"><div class="cellular-sim-card-head"><span class="cellular-sim-icon" aria-hidden="true">SIM ${sim.slot}</span><div><h3>SIM ${sim.slot}</h3><span class="subtle">${present ? 'Present' : escapeOr(sim.state || 'Not reported')}</span></div></div><div class="cellular-sim-carrier">${escapeHtml(carrier)}</div><div class="cellular-sim-fields"><div><small>SIM state</small><b>${escapeOr(sim.state)}</b></div><div><small>Network</small><b>${escapeOr(sim.network_type)}</b></div><div><small>Operator code</small><b>${escapeOr(sim.numeric)}</b></div><div><small>Country</small><b>${escapeOr(sim.country)}</b></div></div></article>`;
        };
        return `<section class="cellular-header"><div><span class="cellular-indicator"><i class="cellular-indicator-dot ${s.mobile_data_enabled ? '' : 'standby'}"></i> CELLULAR NETWORK</span><h2>${escapeOr(s.cellular_operator || 'Mobile network')}</h2><span class="subtle">${escapeOr(s.cellular_network_type)} · ${s.mobile_data_enabled == null ? 'Data status unavailable' : s.mobile_data_enabled ? 'Mobile data on' : 'Mobile data off'}</span></div><button class="button" data-refresh>${icon('e145')} Refresh</button></section>
          <section class="cellular-traffic-grid">
            <article class="card cellular-traffic-card"><div class="stat-card-title"><span aria-hidden="true">↓</span> MOBILE DOWNLOAD</div><strong>${formatRate(mobileRxRate)}</strong><span>Live receive speed</span><small>${formatBytes(mobileRx)} received since boot</small><div class="cellular-mini-chart">${renderSparklineSvg(hist.map((sample) => sample.mobileRxRate || 0), Math.max(1024, ...hist.map((sample) => sample.mobileRxRate || 0)), null, '#38bdf8')}</div></article>
            <article class="card cellular-traffic-card"><div class="stat-card-title"><span aria-hidden="true">↑</span> MOBILE UPLOAD</div><strong>${formatRate(mobileTxRate)}</strong><span>Live transmit speed</span><small>${formatBytes(mobileTx)} sent since boot</small><div class="cellular-mini-chart">${renderSparklineSvg(hist.map((sample) => sample.mobileTxRate || 0), Math.max(1024, ...hist.map((sample) => sample.mobileTxRate || 0)), null, 'var(--accent)')}</div></article>
          </section>
          <section class="cellular-sim-grid">${slots.map(simCard).join('')}</section>
          <section class="card cellular-interface-card"><div class="card-head"><div><h3>Mobile data interfaces</h3><span class="subtle">Cellular counters only · Wi-Fi is excluded</span></div><span class="chip">${mobileIfaces.length} found</span></div>${mobileIfaces.length ? `<div class="storage-device-list">${mobileIfaces.map((iface) => `<article class="storage-device-row"><b>${escapeHtml(iface.name)}</b><span>↓ ${formatBytes(iface.rx_bytes)} · ${formatRate(mobileRxRate)}</span><span>↑ ${formatBytes(iface.tx_bytes)} · ${formatRate(mobileTxRate)}</span></article>`).join('')}</div>` : empty('No mobile data counters', 'Android did not expose a cellular interface counter. Wi-Fi traffic is not included.')}</section>`;
      }
