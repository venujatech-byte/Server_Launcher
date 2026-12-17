import { $, action, content, empty, escapeHtml, icon, invokeOrFail, state, toast } from '../runtime.js';
import { bindPhotoLightbox, photoLightbox } from './photo-lightbox.js';

export async function loadPhotoPage(reset = false) {
    if (state.photosPageLoading || (!reset && !state.photosHasMore) || !state.serial) return;
    state.photosPageLoading = true;
    const serial = state.serial;
    if (reset) { state.data = []; state.photosCursor = null; state.photosTotal = null; state.photosHasMore = true; }
    if (reset) invokeOrFail('adb_photos_count', { serial }).then((total) => {
      if (serial !== state.serial || state.tab !== 'photos') return;
      state.photosTotal = total;
      if (!state.photosPageLoading) renderPhotos();
    }).catch(() => {});
    try {
      const page = await invokeOrFail('adb_photos_page', { serial, cursor: reset ? null : state.photosCursor });
      if (serial !== state.serial || state.tab !== 'photos') return;
      state.data = reset ? page.items : state.data.concat(page.items);
      state.photosCursor = page.next_cursor;
      state.photosHasMore = Boolean(page.next_cursor);
    } catch (error) {
      toast(String(error), true);
    } finally {
      state.photosPageLoading = false;
    }
  }

export function renderPhotos() {
    document.querySelector('.photo-context-menu')?.remove();
    const rows = state.data || [];
    const q = (state.photosSearch || '').trim().toLowerCase();
    const album = state.photosAlbum || 'all';

    const getAlbum = (p) => {
      const path = (p.path || '').toLowerCase();
      const name = (p.name || '').toLowerCase();
      if (path.includes('/screenshots/') || name.includes('screenshot')) return 'screenshots';
      if (path.includes('/download')) return 'downloads';
      if (path.includes('/dcim/') || path.includes('/camera/')) return 'camera';
      return 'other';
    };

    const filtered = rows.filter(p => {
      if (album === 'camera' && getAlbum(p) !== 'camera') return false;
      if (album === 'screenshots' && getAlbum(p) !== 'screenshots') return false;
      if (album === 'downloads' && getAlbum(p) !== 'downloads') return false;
      if (q && !((p.name || '').toLowerCase().includes(q) || (p.path || '').toLowerCase().includes(q))) return false;
      return true;
    });
    const visible = filtered;

    const isSelected = (path) => state.photosSelected.has(path);
    const density = state.photosDensity || 'comfortable';

    content.innerHTML = `
      <div class="photos-page">
        <!-- Top Header Card -->
        <header class="photos-header-card">
          <div class="photos-header-info">
            <h2>${icon("e0f7")} Camera Roll & Gallery</h2>
            <div class="photos-header-sub">${state.photosTotal == null ? 'Counting photos…' : `${state.photosTotal} photos total`} · ${rows.length} loaded</div>
          </div>
          <div class="photos-header-actions">
            <button class="button tonal" id="photo-upload-btn">${icon("e0cc")} Push Photo to Device</button>
            <button class="button" data-refresh>${icon("e145")} Refresh</button>
          </div>
        </header>

        <!-- Filter & Search Toolbar -->
        <div class="photos-filter-bar">
          <div class="photos-albums">
            <button class="album-pill ${album === 'all' ? 'active' : ''}" data-album="all">${icon("e0d7")} All (${state.photosTotal ?? rows.length})</button>
            <button class="album-pill ${album === 'camera' ? 'active' : ''}" data-album="camera">${icon("e0f7")} Camera</button>
            <button class="album-pill ${album === 'screenshots' ? 'active' : ''}" data-album="screenshots">${icon("e14f")} Screenshots</button>
            <button class="album-pill ${album === 'downloads' ? 'active' : ''}" data-album="downloads">${icon("e0cc")} Downloads</button>
          </div>

          <div style="display:flex; align-items:center; gap:8px;">
            <div class="photos-search-wrap">
              <svg class="photos-search-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><circle cx="11" cy="11" r="7"></circle><path d="m20 20-4-4"></path></svg>
              <input id="photos-search-input" class="photos-search-input" type="search" placeholder="Search photos..." value="${escapeHtml(state.photosSearch)}">
            </div>

            <div class="density-toggle">
              <button class="density-btn ${density === 'compact' ? 'active' : ''}" data-density="compact" title="Compact density">Compact</button>
              <button class="density-btn ${density === 'comfortable' ? 'active' : ''}" data-density="comfortable" title="Comfortable density">Medium</button>
              <button class="density-btn ${density === 'large' ? 'active' : ''}" data-density="large" title="Large cards">Large</button>
            </div>
          </div>
        </div>

        <!-- Photo Grid -->
        ${filtered.length > 0 ? `
          <div class="photo-grid density-${density} ${state.photosSelected.size > 0 ? 'selection-mode' : ''}">
            ${visible.map((p) => {
              const idx = filtered.indexOf(p);
              const selected = isSelected(p.path);
              const cachedSrc = state.photosThumbs[p.path];
              const ext = (p.name.split('.').pop() || 'JPG').toUpperCase();
              return `
                <article class="photo-card ${selected ? 'selected' : ''}" data-photo-path="${escapeHtml(p.path)}">
                  <div class="photo-select-box" data-photo-select="${escapeHtml(p.path)}" title="Select photo">
                    ${selected ? icon("e10b") : ''}
                  </div>
                  <div class="photo-thumb-container" data-photo-view="${idx}">
                    ${cachedSrc ? `
                      <img class="photo-thumb-img" src="${cachedSrc}" alt="${escapeHtml(p.name)}" loading="lazy">
                    ` : `
                      <div class="photo-thumb-placeholder" id="thumb-holder-${idx}">
                        ${icon("e0f7")}
                        <span>${escapeHtml(ext)}</span>
                      </div>
                    `}
                  </div>
                </article>
              `;
            }).join('')}
          </div>
        ` : empty('No photos found', rows.length === 0 ? 'No photos returned from /sdcard/DCIM or MediaStore. Click "Push Photo to Device" to transfer images to the camera roll.' : 'No photos match your filter or search query.')}

        ${state.photosHasMore ? `<div class="photos-load-more" id="photos-load-more" aria-live="polite">${state.photosPageLoading ? 'Loading more photos…' : ''}</div>` : ''}

        <!-- Floating Bulk Selection Bar -->
        ${state.photosSelected.size > 0 ? `
          <div class="photo-floating-bar">
            <span class="photo-selected-count">${state.photosSelected.size} selected</span>
            <button class="button success tonal" id="bulk-download-btn">${icon("e0cc")} Save Selected</button>
            <button class="button danger tonal" id="bulk-delete-btn">${icon("e048")} Delete Selected</button>
            <button class="button tonal" id="bulk-clear-btn">Deselect All</button>
          </div>
        ` : ''}

        <!-- Lightbox Modal -->
        ${photoLightbox(filtered)}
      </div>
    `;

    // 1. Search input
    const searchInput = $('#photos-search-input');
    if (searchInput) {
      searchInput.oninput = (e) => {
        state.photosSearch = e.target.value;
        renderPhotos();
        const fresh = $('#photos-search-input');
        if (fresh) { fresh.focus(); fresh.setSelectionRange(fresh.value.length, fresh.value.length); }
      };
    }

    // 2. Album pills
    document.querySelectorAll('[data-album]').forEach(btn => {
      btn.onclick = () => {
        state.photosAlbum = btn.dataset.album;
        renderPhotos();
      };
    });

    // 3. Density toggle
    document.querySelectorAll('[data-density]').forEach(btn => {
      btn.onclick = () => {
        state.photosDensity = btn.dataset.density;
        renderPhotos();
      };
    });

    const loadMorePhotos = async () => {
      if (state.tab !== 'photos' || !state.photosHasMore || state.photosPageLoading) return;
      const scrollTop = content.scrollTop;
      await loadPhotoPage();
      if (state.tab !== 'photos') return;
      renderPhotos();
      content.scrollTop = scrollTop;
    };
    state.photosObserver?.disconnect();
    if (state.photosHasMore && 'IntersectionObserver' in window) {
      state.photosObserver = new IntersectionObserver((entries) => {
        if (entries.some((entry) => entry.isIntersecting)) loadMorePhotos();
      }, { root: content, rootMargin: '240px' });
      state.photosObserver.observe($('#photos-load-more'));
    } else if (state.photosHasMore) {
      content.onscroll = () => {
        if (content.scrollTop + content.clientHeight >= content.scrollHeight - 240) loadMorePhotos();
      };
    } else {
      content.onscroll = null;
    }

    // 4. Push / Upload photo
    const uploadBtn = $('#photo-upload-btn');
    if (uploadBtn) {
      uploadBtn.onclick = async () => {
        try {
          const filePath = await action('pick_file', 'jpg,jpeg,png,webp');
          if (filePath) {
            toast('Pushing photo to /sdcard/DCIM/Camera/...');
            await action('push_photo', filePath);
            toast('Photo pushed and scanned into gallery!');
            await loadPhotoPage(true);
            renderPhotos();
          }
        } catch (err) {
          if (!String(err).includes('cancelled')) toast(String(err), true);
        }
      };
    }

    // 5. Lightbox open
    document.querySelectorAll('[data-photo-view]').forEach(el => {
      el.onclick = async (e) => {
        e.stopPropagation();
        const idx = Number(el.dataset.photoView);
        state.photosLightboxIndex = idx;
        renderPhotos();
        const targetPhoto = filtered[idx];
        if (targetPhoto && !state.photosCache[targetPhoto.path]) {
          try {
            const src = await invokeOrFail('adb_photo_preview', { serial: state.serial, path: targetPhoto.path });
            state.photosCache[targetPhoto.path] = src;
            const container = $('#lightbox-img-container');
            if (container && state.photosLightboxIndex === idx) {
              container.innerHTML = `<img src="${src}" alt="${escapeHtml(targetPhoto.name)}">`;
            }
          } catch (err) {
            toast('Failed to load image preview: ' + err, true);
          }
        }
      };
    });

    document.querySelectorAll('.photo-card').forEach((card) => card.addEventListener('contextmenu', (event) => {
      event.preventDefault();
      const index = Number(card.querySelector('[data-photo-view]')?.dataset.photoView);
      const photo = filtered[index];
      if (!photo) return;
      document.querySelector('.photo-context-menu')?.remove();
      const menu = document.createElement('div');
      menu.className = 'photo-context-menu';
      menu.style.left = `${Math.min(event.clientX, window.innerWidth - 170)}px`;
      menu.style.top = `${Math.min(event.clientY, window.innerHeight - 150)}px`;
      menu.innerHTML = '<button data-photo-menu="open">Open</button><button data-photo-menu="save">Save to PC</button><button data-photo-menu="delete" class="danger">Delete</button>';
      document.body.append(menu);
      const close = (outsideEvent) => {
        if (!menu.contains(outsideEvent.target)) { menu.remove(); window.removeEventListener('pointerdown', close); }
      };
      window.addEventListener('pointerdown', close);
      menu.onclick = async (click) => {
        const choice = click.target.closest('[data-photo-menu]')?.dataset.photoMenu;
        menu.remove(); window.removeEventListener('pointerdown', close);
        if (choice === 'open') document.querySelector(`[data-photo-view="${index}"]`)?.click();
        if (choice === 'save') await action('download_photo', photo.path);
        if (choice === 'delete' && confirm(`Delete ${photo.name} from the device?`)) {
          await action('delete_photo', photo.path);
          delete state.photosCache[photo.path];
          state.photosSelected.delete(photo.path);
          await loadPhotoPage(true);
          renderPhotos();
        }
      };
    }));

    // 6. Selection checkbox
    document.querySelectorAll('[data-photo-select]').forEach(box => {
      box.onclick = (e) => {
        e.stopPropagation();
        const path = box.dataset.photoSelect;
        if (state.photosSelected.has(path)) {
          state.photosSelected.delete(path);
        } else {
          state.photosSelected.add(path);
        }
        renderPhotos();
      };
    });

    // 8. Bulk action bar
    const bulkDownload = $('#bulk-download-btn');
    if (bulkDownload) {
      bulkDownload.onclick = async () => {
        const paths = Array.from(state.photosSelected);
        toast(`Saving ${paths.length} photos to PC Downloads...`);
        for (const p of paths) {
          try { await action('download_photo', p); } catch {}
        }
        toast(`Exported ${paths.length} photos!`);
      };
    }

    const bulkDelete = $('#bulk-delete-btn');
    if (bulkDelete) {
      bulkDelete.onclick = async () => {
        const paths = Array.from(state.photosSelected);
        if (confirm(`Permanently delete ${paths.length} selected photos from your device?`)) {
          for (const p of paths) {
            try {
              await action('delete_photo', p);
              delete state.photosCache[p];
            } catch {}
          }
          state.photosSelected.clear();
          toast(`Deleted ${paths.length} photos.`);
          await loadPhotoPage(true);
          renderPhotos();
        }
      };
    }

    const bulkClear = $('#bulk-clear-btn');
    if (bulkClear) {
      bulkClear.onclick = () => {
        state.photosSelected.clear();
        renderPhotos();
      };
    }

    bindPhotoLightbox(filtered, renderPhotos);
    void loadPhotoThumbnails(visible);
  }

async function loadPhotoThumbnails(photos) {
    const serial = state.serial;
    const loadOne = async (photo) => {
      if (state.photosThumbs[photo.path] || state.photosThumbLoading.has(photo.path)) return;
      state.photosThumbLoading.add(photo.path);
      try {
        const src = await invokeOrFail('adb_photo_thumbnail', { serial, path: photo.path });
        if (serial !== state.serial) return;
        state.photosThumbs[photo.path] = src;
        const card = [...document.querySelectorAll('.photo-card')].find((item) => item.dataset.photoPath === photo.path);
        const holder = card?.querySelector('.photo-thumb-placeholder');
        if (holder) {
          const image = document.createElement('img');
          image.className = 'photo-thumb-img'; image.alt = photo.name; image.loading = 'lazy'; image.src = src;
          holder.replaceWith(image);
        }
      } catch {
        // Keep the file-type placeholder when this image cannot be decoded.
      } finally {
        state.photosThumbLoading.delete(photo.path);
      }
    };
    for (let index = 0; index < photos.length; index += 2) {
      await Promise.all(photos.slice(index, index + 2).map(loadOne));
    }
  }
