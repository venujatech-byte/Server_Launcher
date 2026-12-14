import { $, escapeHtml, icon, invokeOrFail, state } from '../runtime.js';

export function photoLightbox(filtered) {
    return state.photosLightboxIndex !== null && filtered[state.photosLightboxIndex] ? (() => {
          const p = filtered[state.photosLightboxIndex];
          const cachedSrc = state.photosCache[p.path];
          return `
            <div class="photo-lightbox" id="photo-lightbox-modal">
              <div class="lightbox-topbar">
                <div class="lightbox-title-box">
                  ${icon("e0f7")}
                  <span class="lightbox-filename">${escapeHtml(p.name)}</span>
                  <span class="lightbox-counter">${state.photosLightboxIndex + 1} / ${filtered.length}</span>
                </div>
                <div class="lightbox-actions">
                  <button class="button" id="lightbox-close-btn">Close</button>
                </div>
              </div>

              <div class="lightbox-stage">
                ${state.photosLightboxIndex > 0 ? `
                  <button class="lightbox-nav-btn prev" id="lightbox-prev-btn" title="Previous photo (←)">‹</button>
                ` : ''}
                <div id="lightbox-img-container" style="display:grid; place-items:center; width:100%; height:100%;">
                  ${cachedSrc ? `
                    <img src="${cachedSrc}" alt="${escapeHtml(p.name)}">
                  ` : `
                    <div class="page-loading-card" style="padding:24px 32px; max-width:320px;">
                      <div class="loading-brand-container" style="width:68px; height:68px; margin-bottom:14px;">
                        <img src="./icon.png" alt="Loading" class="loading-brand-logo" style="width:46px; height:46px;" onerror="this.style.display='none';" />
                        <div class="loading-ring-pulse"></div>
                      </div>
                      <div class="loading-heading" style="font-size:14px;">Loading photo…</div>
                      <div class="loading-subtext">Fetching original bytes from Android storage</div>
                    </div>
                  `}
                </div>
                ${state.photosLightboxIndex < filtered.length - 1 ? `
                  <button class="lightbox-nav-btn next" id="lightbox-next-btn" title="Next photo (→)">›</button>
                ` : ''}
              </div>

              <div class="lightbox-footer">
                <span>Press ← / → to navigate, Esc to close</span>
              </div>
            </div>
          `;
        })() : '';
}

export function bindPhotoLightbox(filtered, renderPhotos) {
    // 9. Lightbox controls
    const lightboxModal = $('#photo-lightbox-modal');
    if (lightboxModal && state.photosLightboxIndex !== null) {
      const closeLb = () => { state.photosLightboxIndex = null; renderPhotos(); };

      const closeBtn = $('#lightbox-close-btn');
      if (closeBtn) closeBtn.onclick = closeLb;

      const prevBtn = $('#lightbox-prev-btn');
      if (prevBtn) {
        prevBtn.onclick = () => {
          if (state.photosLightboxIndex > 0) {
            state.photosLightboxIndex--;
            renderPhotos();
            const prevP = filtered[state.photosLightboxIndex];
            if (prevP && !state.photosCache[prevP.path]) {
              invokeOrFail('adb_photo_preview', { serial: state.serial, path: prevP.path }).then(src => {
                state.photosCache[prevP.path] = src;
                const container = $('#lightbox-img-container');
                if (container) container.innerHTML = `<img src="${src}" alt="${escapeHtml(prevP.name)}">`;
              });
            }
          }
        };
      }

      const nextBtn = $('#lightbox-next-btn');
      if (nextBtn) {
        nextBtn.onclick = () => {
          if (state.photosLightboxIndex < filtered.length - 1) {
            state.photosLightboxIndex++;
            renderPhotos();
            const nextP = filtered[state.photosLightboxIndex];
            if (nextP && !state.photosCache[nextP.path]) {
              invokeOrFail('adb_photo_preview', { serial: state.serial, path: nextP.path }).then(src => {
                state.photosCache[nextP.path] = src;
                const container = $('#lightbox-img-container');
                if (container) container.innerHTML = `<img src="${src}" alt="${escapeHtml(nextP.name)}">`;
              });
            }
          }
        };
      }

      const keyHandler = (e) => {
        if (state.photosLightboxIndex === null) {
          window.removeEventListener('keydown', keyHandler);
          return;
        }
        if (e.key === 'Escape') {
          closeLb();
        } else if (e.key === 'ArrowLeft' && prevBtn) {
          prevBtn.click();
        } else if (e.key === 'ArrowRight' && nextBtn) {
          nextBtn.click();
        }
      };
      if (window.__photoKeyHandler) window.removeEventListener('keydown', window.__photoKeyHandler);
      window.__photoKeyHandler = keyHandler;
      window.addEventListener('keydown', keyHandler);
    }
}
