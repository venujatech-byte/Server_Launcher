import { $, action, content, empty, escapeHtml, icon, invokeOrFail, state, toast } from '../runtime.js';

export async function renderCalls() {
    const rows = state.data || [];
    if (!state.contacts || state.contactsSerial !== state.serial) {
      const serial = state.serial;
      try {
        const contacts = await invokeOrFail('adb_data', { serial, section: 'contacts', path: null }) || [];
        if (serial !== state.serial || state.tab !== 'calls') return;
        state.contacts = contacts;
        state.contactsSerial = serial;
        state.contactsError = '';
      } catch (error) {
        if (serial !== state.serial || state.tab !== 'calls') return;
        state.contacts = [];
        state.contactsSerial = serial;
        state.contactsError = String(error);
      }
    }
    const contacts = state.contacts || [];
    const subtab = state.callsSubtab || 'contacts';

    content.innerHTML = `
      <div class="comm-page">
        <div class="comm-layout calls-layout">
          <section class="card comm-list-pane">
            <div class="comm-tab-pills">
              <button class="comm-tab-pill ${subtab === 'calls' ? 'active' : ''}" data-calls-subtab="calls">
                <span class="icon">&#xe0b0;</span>
                <span>Recent Calls (${rows.length})</span>
              </button>
              <button class="comm-tab-pill ${subtab === 'contacts' ? 'active' : ''}" data-calls-subtab="contacts">
                <span class="icon">&#xe7fd;</span>
                <span>Contacts (${contacts.length})</span>
              </button>
            </div>

            ${subtab === 'calls' ? `
              <div class="card-head" style="margin-top: 4px;">
                <div>
                  <h3>Recent Calls History</h3>
                  <span class="subtle">${rows.length} call records logged</span>
                </div>
              </div>
              <input id="call-filter" class="input" type="search" placeholder="Search recent calls..." aria-label="Search recent calls">
              <div id="call-list" class="comm-list">
                ${rows.length ? rows.map((call) => `
                  <article class="comm-row call-row" data-pick-number="${escapeHtml(call.number)}">
                    <span class="comm-avatar call-avatar">${icon(call.kind === 'Missed' ? 'e11b' : 'e135')}</span>
                    <span class="comm-row-copy">
                      <span class="comm-row-top">
                        <b>${escapeHtml(call.name || call.number || 'Unknown caller')}</b>
                        <time>${escapeHtml(call.time)}</time>
                      </span>
                      <span class="comm-preview">${escapeHtml(call.kind)} · ${escapeHtml(call.duration)} · ${escapeHtml(call.number)}</span>
                    </span>
                    <button class="button tonal call-back" data-action="call" data-value="${escapeHtml(call.number)}" aria-label="Call ${escapeHtml(call.name || call.number)}" title="Call back">
                      <span class="icon">&#xe0cd;</span>
                    </button>
                  </article>
                `).join('') : empty('No call history', 'Recent calls will appear here when recorded on the device.')}
              </div>
            ` : `
              <div class="card-head" style="margin-top: 4px;">
                <div>
                  <h3>Device Contacts</h3>
                  <span class="subtle">${contacts.length} entries in address book</span>
                </div>
              </div>
              <input id="contact-filter" class="input" type="search" placeholder="Search contacts by name or phone..." aria-label="Search contacts">
              <div id="contact-list" class="comm-list">
                ${contacts.length ? contacts.map((contact) => `
                  <article class="comm-row contact-row" data-pick-number="${escapeHtml(contact.number)}">
                    <span class="comm-avatar contact-avatar">${escapeHtml((contact.name || contact.number || '?').slice(0, 1).toUpperCase())}</span>
                    <span class="comm-row-copy">
                      <span class="comm-row-top">
                        <b>${escapeHtml(contact.name || 'Unnamed')}</b>
                      </span>
                      <span class="comm-preview"><span class="mono">${escapeHtml(contact.number)}</span></span>
                    </span>
                    <button class="button tonal call-back" data-action="call" data-value="${escapeHtml(contact.number)}" aria-label="Call ${escapeHtml(contact.name)}" title="Call contact">
                      <span class="icon">&#xe0cd;</span>
                    </button>
                  </article>
                `).join('') : empty(state.contactsError ? 'Contacts unavailable' : 'No contacts found', state.contactsError || 'No saved phone numbers on this device.')}
              </div>
            `}
          </section>

          <section class="card comm-dial-pane">
            <div class="dialer-title">
              <div>
                <h3>Call controls</h3>
                <div class="subtle">Answer on device · route audio with Android</div>
              </div>
              <span class="badge">PHONE</span>
            </div>

            <div class="call-control-window">
              <span class="call-control-avatar">${icon("e0cd")}</span>
              <div class="call-control-copy"><b>Android call</b><span>Use device or connected headset for audio</span></div>
              <button class="button tonal" data-action="bluetooth_auto_connect" title="Open Android Bluetooth pairing">Bluetooth</button>
              <button class="button success tonal" data-action="answer_call" title="Answer a ringing call">Answer</button>
              <button class="button danger tonal" data-action="hangup" title="End an ongoing call">End</button>
            </div>

            <div class="dial-input-container">
              <input id="dial-number" class="input dial-input" placeholder="Enter phone number..." inputmode="tel" autocomplete="tel">
              <button id="dial-backspace" class="dial-backspace-btn" title="Delete last digit">
                <span class="icon">&#xe14a;</span>
              </button>
            </div>

            <div class="keypad">
              ${[
                { k: '1', s: '' }, { k: '2', s: 'ABC' }, { k: '3', s: 'DEF' },
                { k: '4', s: 'GHI' }, { k: '5', s: 'JKL' }, { k: '6', s: 'MNO' },
                { k: '7', s: 'PQRS' }, { k: '8', s: 'TUV' }, { k: '9', s: 'WXYZ' },
                { k: '*', s: '' }, { k: '0', s: '+' }, { k: '#', s: '' }
              ].map(({ k, s }) => `
                <button class="button key dial-key-btn" data-key="${k}" aria-label="${k}">
                  <span class="key-digit">${k}</span>
                  ${s ? `<span class="key-sub">${s}</span>` : ''}
                </button>
              `).join('')}
            </div>

            <div class="dial-actions-row">
              <button class="button success dial-submit" id="dial-call" title="Place phone call">
                <span class="icon">&#xe0cd;</span>
                <span>Call</span>
              </button>
            </div>
            <p class="subtle dial-note">Calls use the device SIM. Android may ask you to select a SIM or confirm.</p>
          </section>
        </div>
      </div>
    `;

    document.querySelectorAll('[data-calls-subtab]').forEach(btn => {
      btn.onclick = () => {
        state.callsSubtab = btn.dataset.callsSubtab;
        renderCalls();
      };
    });

    const callFilter = $('#call-filter');
    if (callFilter) {
      callFilter.oninput = (e) => {
        const q = e.target.value.toLowerCase();
        document.querySelectorAll('.call-row').forEach(row => {
          row.hidden = !row.textContent.toLowerCase().includes(q);
        });
      };
    }

    const contactFilter = $('#contact-filter');
    if (contactFilter) {
      contactFilter.oninput = (e) => {
        const q = e.target.value.toLowerCase();
        document.querySelectorAll('.contact-row').forEach(row => {
          row.hidden = !row.textContent.toLowerCase().includes(q);
        });
      };
    }

    document.querySelectorAll('[data-pick-number]').forEach(row => {
      row.onclick = (e) => {
        if (e.target.closest('button')) return;
        const num = row.dataset.pickNumber;
        if (num) {
          const input = $('#dial-number');
          if (input) {
            input.value = num;
            input.focus();
          }
        }
      };
    });

    document.querySelectorAll('[data-key]').forEach(k => {
      k.onclick = () => {
        const input = $('#dial-number');
        if (input) {
          input.value += k.dataset.key;
          input.focus();
        }
      };
    });

    const backspaceBtn = $('#dial-backspace');
    if (backspaceBtn) {
      backspaceBtn.onclick = () => {
        const input = $('#dial-number');
        if (input && input.value.length > 0) {
          input.value = input.value.slice(0, -1);
          input.focus();
        }
      };
    }

    const callBtn = $('#dial-call');
    if (callBtn) {
      callBtn.onclick = async () => {
        const input = $('#dial-number');
        const num = input ? input.value.trim() : '';
        if (num) {
          callBtn.disabled = true;
          try {
            await action('call', num);
          } catch (err) {
            // action() already displays the Android error.
          } finally {
            callBtn.disabled = false;
          }
        } else {
          toast('Enter a phone number to call.', true);
        }
      };
    }
  }
