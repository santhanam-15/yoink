(() => {
  const LOGO_URL = chrome.runtime.getURL('icons/icon32.png');
  const DL_SVG = `<img src="${LOGO_URL}" alt="">`;

  let lastMenuUrl = '';
  let shadowHost = null;
  let shadowRoot = null;

  function ensureShadowUI() {
    if (shadowRoot) return shadowRoot;
    shadowHost = document.createElement('div');
    shadowHost.id = 'yoink-shadow-host';
    document.documentElement.appendChild(shadowHost);
    shadowRoot = shadowHost.attachShadow({ mode: 'open' });
    shadowRoot.innerHTML = `
      <style>
        :host { all: initial; font-family: "Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif; }
        .toast {
          position: fixed;
          right: 20px;
          bottom: 20px;
          z-index: 2147483647;
          background: #1a1b2c;
          color: #f5f3f8;
          border: 1px solid #35375a;
          border-left: 3px solid #e0103a;
          border-radius: 10px;
          padding: 10px 14px;
          font-size: 13px;
          box-shadow: 0 12px 32px rgba(0,0,0,0.45);
          opacity: 0;
          transform: translateY(10px);
          pointer-events: none;
          transition: opacity 0.2s ease, transform 0.2s ease;
        }
        .toast.show { opacity: 1; transform: translateY(0); }
        .toast.ok { border-left-color: #4ade9b; }
        .backdrop {
          position: fixed;
          inset: 0;
          z-index: 2147483646;
          background: rgba(10, 10, 18, 0.72);
          display: grid;
          place-items: center;
          padding: 16px;
        }
        .backdrop[hidden] { display: none; }
        .dlg {
          width: min(560px, 95vw);
          max-height: 88vh;
          display: flex;
          flex-direction: column;
          background: #212236;
          color: #f5f3f8;
          border: 1px solid #35375a;
          border-radius: 12px;
          box-shadow: 0 24px 64px rgba(0,0,0,0.6);
          overflow: hidden;
          font-size: 13px;
        }
        .dh {
          display: flex;
          align-items: center;
          gap: 12px;
          padding: 14px 16px;
          background: #1a1b2c;
          border-bottom: 1px solid #35375a;
        }
        .dh img { width: 84px; height: 48px; object-fit: cover; border-radius: 6px; background: #131422; flex: none; }
        .dh h3 { margin: 0; font-size: 14px; line-height: 1.3; display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
        .mut { color: #a8a9c2; font-size: 12px; }
        .x { margin-left: auto; background: none; border: 0; color: #a8a9c2; font-size: 18px; cursor: pointer; padding: 4px 8px; }
        .x:hover { color: #fff; }
        .db { padding: 14px 16px; overflow-y: auto; display: grid; gap: 12px; }
        .g2 { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
        label { display: grid; gap: 4px; font-size: 12px; color: #a8a9c2; }
        select {
          background: #181929;
          color: #f5f3f8;
          border: 1px solid #35375a;
          border-radius: 6px;
          padding: 7px 10px;
          font: inherit;
        }
        .tiles { display: grid; grid-template-columns: repeat(auto-fill, minmax(96px, 1fr)); gap: 8px; }
        .tile {
          background: #181929;
          color: #f5f3f8;
          border: 1px solid #35375a;
          border-radius: 8px;
          padding: 8px 10px;
          text-align: left;
          cursor: pointer;
          font: inherit;
        }
        .tile:hover { border-color: #ff7a59; }
        .tile.on { border-color: #ff7a59; background: #2e2030; }
        .tile b { display: block; font-size: 13px; }
        .pl { max-height: 160px; overflow-y: auto; display: grid; gap: 6px; }
        .pl-item { display: flex; align-items: center; gap: 8px; background: #181929; border: 1px solid #35375a; border-radius: 6px; padding: 6px 10px; color: #f5f3f8; font-size: 12px; }
        .df {
          display: flex;
          justify-content: flex-end;
          gap: 8px;
          padding: 12px 16px;
          background: #1a1b2c;
          border-top: 1px solid #35375a;
        }
        .btn {
          border: 1px solid #35375a;
          background: #181929;
          color: #f5f3f8;
          border-radius: 6px;
          padding: 7px 14px;
          font: 600 12.5px/1 "Segoe UI", system-ui, sans-serif;
          cursor: pointer;
        }
        .btn.pri { background: #e0103a; border-color: #e0103a; color: #fff; }
        .btn.pri:hover { filter: brightness(1.08); }
        .float-btn {
          position: fixed;
          top: 0;
          left: 0;
          z-index: 2147483647;
          display: grid;
          place-items: center;
          width: 32px;
          height: 32px;
          padding: 0;
          border: 1px solid rgba(255, 255, 255, 0.28);
          border-radius: 8px;
          background: rgba(19, 20, 34, 0.92);
          cursor: pointer;
          opacity: 0;
          pointer-events: none;
          box-shadow: 0 4px 14px rgba(0, 0, 0, 0.55);
          backdrop-filter: blur(6px);
          transition: opacity 0.12s ease, background 0.14s ease, border-color 0.14s ease;
          will-change: transform, opacity;
        }
        .float-btn.show {
          opacity: 1;
          pointer-events: auto;
        }
        .float-btn:hover {
          background: #e0103a;
          border-color: #e0103a;
        }
        .float-btn img {
          display: block;
          width: 22px;
          height: 22px;
          border-radius: 5px;
          object-fit: cover;
          pointer-events: none;
        }
      </style>
      <button type="button" class="float-btn" id="floatBtn" title="Download with Yoink">${DL_SVG}</button>
      <div class="toast" id="toast"></div>
      <div class="backdrop" id="bd" hidden>
        <div class="dlg" role="dialog" aria-modal="true">
          <div class="dh">
            <img id="dThumb" alt="">
            <div style="min-width:0;flex:1">
              <h3 id="dTitle">Loading…</h3>
              <div class="mut" id="dMeta">Fetching formats from Yoink…</div>
            </div>
            <button class="x" id="dClose" aria-label="Close">✕</button>
          </div>
          <div class="db" id="dBody"></div>
          <div class="df">
            <button class="btn" id="dCancel">Cancel</button>
            <button class="btn pri" id="dGo">Download with Yoink</button>
          </div>
        </div>
      </div>
    `;
    const close = () => { shadowRoot.getElementById('bd').hidden = true; };
    shadowRoot.getElementById('dClose').onclick = close;
    shadowRoot.getElementById('dCancel').onclick = close;
    shadowRoot.getElementById('bd').onclick = (e) => {
      if (e.target.id === 'bd') close();
    };
    const floatBtn = shadowRoot.getElementById('floatBtn');
    floatBtn.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      if (activeHoverUrl) triggerYoink(activeHoverUrl);
    });
    return shadowRoot;
  }

  let toastTimer = null;
  function showToast(msg, ok = false) {
    const root = ensureShadowUI();
    const el = root.getElementById('toast');
    el.textContent = msg;
    el.className = `toast show${ok ? ' ok' : ''}`;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => el.classList.remove('show'), 3200);
  }

  function sendMsg(msg) {
    return new Promise((resolve) => {
      chrome.runtime.sendMessage(msg, (res) => resolve(res || { ok: false, error: 'No response' }));
    });
  }

  function absYtUrl(href) {
    if (!href) return '';
    try {
      const u = new URL(href, location.origin);
      if (/(^|\.)youtube\.com$|(^|\.)youtu\.be$/i.test(u.hostname)) {
        return u.toString();
      }
      return '';
    } catch {
      return '';
    }
  }

  function openQualityDialog(url, info) {
    const root = ensureShadowUI();
    const isPlaylist = Array.isArray(info.items);
    const title = info.title || 'YouTube Media';
    root.getElementById('dTitle').textContent = title;
    root.getElementById('dMeta').textContent = isPlaylist
      ? `Playlist · ${info.items.length} videos`
      : 'Select download mode, format & quality';
    const img = root.getElementById('dThumb');
    img.src = info.thumbnail_url || '';
    img.style.display = info.thumbnail_url ? 'block' : 'none';

    const body = root.getElementById('dBody');
    let selectedMode = 'video';
    let selectedFmt = 'mp4';
    let selectedQuality = 'best';

    const heights = isPlaylist
      ? [2160, 1440, 1080, 720, 480, 360]
      : [...new Set((info.video_formats || []).map((f) => f.height).filter(Boolean))].sort((a, b) => b - a);
    const qList = heights.length ? ['best', ...heights] : ['best', 1080, 720, 480, 360];

    const renderBody = () => {
      const fmts = selectedMode === 'audio' ? ['mp3', 'm4a', 'opus', 'flac', 'wav'] : selectedMode === 'subtitles' ? ['srt', 'vtt'] : ['mp4', 'mkv', 'webm'];
      if (!fmts.includes(selectedFmt)) selectedFmt = fmts[0];
      const qualities = selectedMode === 'audio' ? ['best', 192, 160, 128, 96] : qList;
      if (!qualities.includes(selectedQuality)) selectedQuality = 'best';

      body.innerHTML = `
        <div class="g2">
          <label>Download
            <select id="yMode">
              <option value="video" ${selectedMode === 'video' ? 'selected' : ''}>Video</option>
              <option value="audio" ${selectedMode === 'audio' ? 'selected' : ''}>Audio</option>
              <option value="subtitles" ${selectedMode === 'subtitles' ? 'selected' : ''}>Subtitles</option>
            </select>
          </label>
          <label>Format
            <select id="yFmt">${fmts.map((f) => `<option value="${f}" ${f === selectedFmt ? 'selected' : ''}>${f.toUpperCase()}</option>`).join('')}</select>
          </label>
        </div>
        ${selectedMode === 'subtitles' ? '' : `
        <div>
          <div class="mut" style="margin-bottom:6px">Quality</div>
          <div class="tiles">
            ${qualities.map((q) => {
              const lbl = q === 'best' ? 'Best' : (selectedMode === 'audio' ? `${q} kbps` : `${q}p`);
              return `<button type="button" class="tile ${String(q) === String(selectedQuality) ? 'on' : ''}" data-q="${q}"><b>${lbl}</b></button>`;
            }).join('')}
          </div>
        </div>`}
        ${isPlaylist ? `
        <div>
          <div class="mut" style="margin-bottom:6px">Playlist Videos</div>
          <div class="pl">
            ${info.items.map((it, i) => `<label class="pl-item" style="flex-direction:row"><input type="checkbox" data-idx="${i}" ${it.available !== false ? 'checked' : 'disabled'}><span>${i + 1}. ${it.title}</span></label>`).join('')}
          </div>
        </div>` : ''}
      `;

      body.querySelector('#yMode').onchange = (e) => { selectedMode = e.target.value; renderBody(); };
      body.querySelector('#yFmt').onchange = (e) => { selectedFmt = e.target.value; };
      body.querySelectorAll('.tile').forEach((btn) => {
        btn.onclick = () => {
          selectedQuality = btn.dataset.q === 'best' ? 'best' : Number(btn.dataset.q);
          renderBody();
        };
      });
    };

    renderBody();
    root.getElementById('dGo').onclick = async () => {
      let selectedItems = null;
      if (isPlaylist) {
        selectedItems = [...body.querySelectorAll('.pl input:checked')]
          .map((c) => info.items[Number(c.dataset.idx)])
          .filter(Boolean);
        if (!selectedItems.length) {
          showToast('Select at least one playlist video.');
          return;
        }
      }
      const res = await sendMsg({
        type: 'YOINK_ADD',
        payload: {
          url,
          mode: 'custom',
          media_mode: selectedMode,
          format_ext: selectedFmt,
          quality: selectedQuality,
          items: selectedItems,
          title,
        },
      });
      root.getElementById('bd').hidden = true;
      if (res.ok) showToast('Sent to Yoink queue!', true);
      else showToast(res.error || 'Could not reach Yoink desktop app.');
    };
    root.getElementById('bd').hidden = false;
  }

  async function triggerYoink(url) {
    if (!url) {
      showToast('Could not detect YouTube URL.');
      return;
    }
    const health = await sendMsg({ type: 'YOINK_HEALTH' });
    if (!health.connected) {
      showToast('Yoink desktop app is not running (port 47123).');
      return;
    }
    if (health.smart_mode) {
      const res = await sendMsg({ type: 'YOINK_ADD', payload: { url, mode: 'smart' } });
      if (res.ok) showToast('Sent to Yoink (Smart Mode)!', true);
      else showToast(res.error || 'Failed to add to Yoink.');
      return;
    }
    showToast('Fetching formats from Yoink…');
    const ins = await sendMsg({ type: 'YOINK_INSPECT', url });
    if (!ins.ok) {
      showToast(ins.error || 'Failed to inspect video.');
      return;
    }
    openQualityDialog(url, ins.data);
  }

  chrome.runtime.onMessage.addListener((msg) => {
    if (msg.type === 'YOINK_TRIGGER' && msg.url) {
      triggerYoink(msg.url);
    } else if (msg.type === 'YOINK_COMPLETED_NOTIFY' && msg.title) {
      const fmt = msg.format ? ` (${msg.format})` : '';
      showToast(`Downloaded: ${msg.title}${fmt}`, true);
    }
  });

  // 1. Floating Shadow-DOM hover button (top-left corner on every video/playlist card, immune to inline preview stacking)
  const CARD_SELECTOR = [
    'ytd-rich-item-renderer',
    'yt-lockup-view-model',
    'ytd-video-renderer',
    'ytd-compact-video-renderer',
    'ytd-grid-video-renderer',
    'ytd-playlist-renderer',
    'ytd-playlist-video-renderer',
    'ytd-reel-item-renderer',
    'ytm-shorts-lockup-view-model',
    'ytm-shorts-lockup-view-model-v2',
  ].join(', ');
  const THUMB_SELECTOR = [
    'ytd-thumbnail',
    'yt-thumbnail-view-model',
    '#thumbnail',
    'a.yt-lockup-view-model-wiz__content-image',
    'a.yt-lockup-view-model__content-image',
  ].join(', ');
  const LINK_SELECTOR = 'a#media-container-link[href], a#thumbnail[href], a#video-title-link[href], a#video-title[href], a[href*="watch?v="], a[href*="/shorts/"], a[href*="playlist?list="]';

  let activeHoverUrl = '';
  let activeHoverBox = null;
  let activeCardEl = null;
  let lastPointerX = -1;
  let lastPointerY = -1;
  let hoverRaf = 0;

  function extractYtUrlFrom(el) {
    if (!el) return '';
    if (el.matches?.('a[href]')) {
      const u = absYtUrl(el.getAttribute('href'));
      if (/watch\?v=|\/shorts\/|playlist\?list=/.test(u)) return u;
    }
    const links = el.querySelectorAll(LINK_SELECTOR);
    for (const a of links) {
      const u = absYtUrl(a.getAttribute('href'));
      if (/watch\?v=|\/shorts\/|playlist\?list=/.test(u)) return u;
    }
    return '';
  }

  function pointInRect(x, y, r, pad = 2) {
    return r && r.width > 0 && r.height > 0 &&
      x >= r.left - pad && x <= r.right + pad &&
      y >= r.top - pad && y <= r.bottom + pad;
  }

  function rectsOverlap(a, b) {
    if (!a || !b) return false;
    return a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top;
  }

  function getVisibleRect(el) {
    if (!el || !el.isConnected) return null;
    const r = el.getBoundingClientRect();
    return (r.width >= 48 && r.height >= 36) ? r : null;
  }

  function findVisibleThumbBox(card) {
    if (!card) return null;
    const candidates = card.querySelectorAll(`${THUMB_SELECTOR}, img, video`);
    for (const c of candidates) {
      const r = getVisibleRect(c);
      if (r) return { el: c, rect: r };
    }
    const cr = getVisibleRect(card);
    return cr ? { el: card, rect: cr } : null;
  }

  function findPreviewBox(preview) {
    const candidates = preview.querySelectorAll('video, #inline-preview-player, #player-container, #media-container, ytd-player');
    for (const c of candidates) {
      const r = getVisibleRect(c);
      if (r) return { el: c, rect: r };
    }
    const pr = getVisibleRect(preview);
    return pr ? { el: preview, rect: pr } : null;
  }

  function hideFloatBtn() {
    activeHoverUrl = '';
    activeHoverBox = null;
    activeCardEl = null;
    if (!shadowRoot) return;
    shadowRoot.getElementById('floatBtn')?.classList.remove('show');
  }

  function showFloatBtnAt(rect, url) {
    if (!rect || rect.width < 48 || rect.height < 36 || !url) {
      hideFloatBtn();
      return;
    }
    if (rect.bottom < 0 || rect.top > window.innerHeight || rect.right < 0 || rect.left > window.innerWidth) {
      hideFloatBtn();
      return;
    }
    const root = ensureShadowUI();
    if (shadowHost && !shadowHost.isConnected) {
      document.documentElement.appendChild(shadowHost);
    }
    const btn = root.getElementById('floatBtn');
    const x = Math.round(Math.max(4, Math.min(window.innerWidth - 40, rect.left + 10)));
    const y = Math.round(Math.max(4, Math.min(window.innerHeight - 40, rect.top + 10)));
    activeHoverUrl = url;
    btn.style.transform = `translate3d(${x}px, ${y}px, 0)`;
    btn.classList.add('show');
  }

  function findCardFromPoint(x, y) {
    const stack = document.elementsFromPoint(x, y);
    for (const el of stack) {
      if (el === shadowHost || (shadowHost && shadowHost.contains(el))) {
        return { kind: 'self' };
      }
      const preview = el.closest?.('ytd-video-preview');
      if (preview) {
        const found = findPreviewBox(preview);
        if (found) {
          const url = extractYtUrlFrom(preview);
          return { kind: 'preview', preview, box: found.el, rect: found.rect, url };
        }
      }
      const card = el.closest?.(CARD_SELECTOR);
      if (card) {
        const found = findVisibleThumbBox(card);
        const url = (found ? extractYtUrlFrom(found.el) : '') || extractYtUrlFrom(card);
        if (url && found) {
          return { kind: 'card', card, box: found.el, rect: found.rect, url };
        }
      }
      const thumbOnly = el.closest?.(THUMB_SELECTOR);
      if (thumbOnly) {
        const tRect = getVisibleRect(thumbOnly);
        const url = extractYtUrlFrom(thumbOnly);
        if (url && tRect) {
          return { kind: 'card', card: thumbOnly, box: thumbOnly, rect: tRect, url };
        }
      }
    }
    return null;
  }

  function syncHoverButton() {
    hoverRaf = 0;
    try {
      if (lastPointerX < 0 || lastPointerY < 0) {
        hideFloatBtn();
        return;
      }
      // Never interrupt when the user is interacting with our dialog
      if (shadowRoot && !shadowRoot.getElementById('bd')?.hidden) {
        hideFloatBtn();
        return;
      }
      const hit = findCardFromPoint(lastPointerX, lastPointerY);
      if (hit?.kind === 'self') {
        // Pointer is directly over our floating button: keep it visible!
        return;
      }
      if (hit?.kind === 'preview') {
        const prevRect = activeHoverBox?.isConnected ? activeHoverBox.getBoundingClientRect() : null;
        const url = hit.url || (rectsOverlap(hit.rect, prevRect) ? activeHoverUrl : '');
        if (url) {
          activeHoverBox = hit.box;
          showFloatBtnAt(hit.rect, url);
          return;
        }
      }
      if (hit?.kind === 'card') {
        activeCardEl = hit.card;
        activeHoverBox = hit.box;
        showFloatBtnAt(hit.rect, hit.url);
        return;
      }
      // Fallback: check if an active preview or card is still under the pointer even if inner nodes swapped
      const preview = document.querySelector('ytd-video-preview');
      if (preview) {
        const found = findPreviewBox(preview);
        if (found && pointInRect(lastPointerX, lastPointerY, found.rect)) {
          const pUrl = extractYtUrlFrom(preview) || activeHoverUrl;
          if (pUrl) {
            activeHoverBox = found.el;
            showFloatBtnAt(found.rect, pUrl);
            return;
          }
        }
      }
      if (activeCardEl?.isConnected && activeHoverUrl) {
        const cRect = getVisibleRect(activeCardEl);
        if (cRect && pointInRect(lastPointerX, lastPointerY, cRect)) {
          const boxRect = getVisibleRect(activeHoverBox) || findVisibleThumbBox(activeCardEl)?.rect || cRect;
          showFloatBtnAt(boxRect, activeHoverUrl);
          return;
        }
      }
      hideFloatBtn();
    } catch (err) {
      console.error('[Yoink] hover sync error:', err);
    }
  }

  let hoverTimer = 0;
  function scheduleHoverSync() {
    if (hoverRaf || hoverTimer) return;
    hoverTimer = setTimeout(() => {
      hoverTimer = 0;
      hoverRaf = requestAnimationFrame(syncHoverButton);
    }, 50);
  }

  document.addEventListener('pointermove', (e) => {
    if (Math.abs(e.clientX - lastPointerX) < 4 && Math.abs(e.clientY - lastPointerY) < 4) return;
    lastPointerX = e.clientX;
    lastPointerY = e.clientY;
    scheduleHoverSync();
  }, true);

  document.addEventListener('pointerover', (e) => {
    if (typeof e.clientX === 'number') {
      lastPointerX = e.clientX;
      lastPointerY = e.clientY;
      scheduleHoverSync();
    }
  }, true);

  document.documentElement.addEventListener('mouseleave', () => {
    lastPointerX = -1;
    lastPointerY = -1;
    hideFloatBtn();
  });

  window.addEventListener('scroll', () => {
    if (activeHoverUrl) scheduleHoverSync();
  }, { passive: true, capture: true });

  // 2. Top-left logo button inside active video player (even while playing)
  function injectPlayerButton() {
    if (!location.pathname.startsWith('/watch')) return;
    const player = document.querySelector('#movie_player.html5-video-player, #movie_player, .html5-video-player');
    if (!player || player.querySelector('.yoink-player-btn')) return;
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'yoink-player-btn';
    btn.title = 'Download this video with Yoink';
    btn.innerHTML = `${DL_SVG}`;
    btn.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      triggerYoink(location.href);
    });
    player.appendChild(btn);
  }

  // 3. Playlist header button
  function injectPlaylistButton() {
    if (!location.pathname.startsWith('/playlist')) return;
    const actions = document.querySelector('ytd-playlist-header-renderer .play-menu, ytd-playlist-header-renderer #top-level-buttons-computed, .page-header-view-model-wiz__page-header-content-metadata');
    if (!actions || document.querySelector('.yoink-playlist-btn')) return;
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'yoink-playlist-btn';
    btn.innerHTML = `${DL_SVG}<span>Yoink Playlist</span>`;
    btn.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      triggerYoink(location.href);
    });
    actions.appendChild(btn);
  }

  // 4. Shorts vertical action stack button
  function injectShortsButton() {
    if (!location.pathname.startsWith('/shorts/')) return;
    const stack = document.querySelector('ytd-reel-video-renderer[is-active] #actions');
    if (!stack || stack.querySelector('.yoink-shorts-btn')) return;
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'yoink-shorts-btn';
    btn.title = 'Download Short with Yoink';
    btn.innerHTML = `<span class="yoink-shorts-circle">${DL_SVG}</span><span>Yoink</span>`;
    btn.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      triggerYoink(location.href);
    });
    stack.prepend(btn);
  }

  // 5. Track which video/playlist card opened the 3-dot menu & inject menu item
  document.addEventListener('click', (e) => {
    const menuBtn = e.target.closest('button[aria-label*="Action menu"], ytd-menu-renderer #button, yt-icon-button#button');
    if (!menuBtn) return;
    const card = menuBtn.closest('ytd-rich-item-renderer, ytd-video-renderer, ytd-compact-video-renderer, ytd-playlist-renderer, ytd-grid-video-renderer, ytd-playlist-video-renderer, yt-lockup-view-model');
    if (!card) return;
    const a = card.querySelector('a#thumbnail[href], a#video-title-link[href], a#video-title[href], a[href*="watch?v="], a[href*="playlist?list="]');
    if (a) lastMenuUrl = absYtUrl(a.getAttribute('href'));
  }, true);

  function injectMenuItem() {
    const popup = document.querySelector('ytd-menu-popup-renderer tp-yt-paper-listbox#items');
    if (!popup || popup.querySelector('.yoink-menu-item')) return;
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'yoink-menu-item';
    btn.innerHTML = `${DL_SVG}<span>Download with Yoink</span>`;
    btn.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      document.body.click(); // close YouTube popup
      triggerYoink(lastMenuUrl || location.href);
    });
    popup.prepend(btn);
  }

  let scheduled = 0;
  function scan() {
    if (scheduled) return;
    scheduled = setTimeout(() => {
      scheduled = 0;
      requestAnimationFrame(() => {
        injectPlayerButton();
        injectPlaylistButton();
        injectShortsButton();
        injectMenuItem();
      });
    }, 250);
  }

  scan();
  const mo = new MutationObserver(scan);
  mo.observe(document.documentElement, { childList: true, subtree: true });
  document.addEventListener('yt-navigate-finish', () => {
    hideFloatBtn();
    scan();
  });
})();
