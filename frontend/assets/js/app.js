import { api } from './api.js';
import { initEventBridge, onBackendEvent } from './events.js';
import { formatBytes, formatDuration, formatSpeed, state } from './state.js';

function escapeHtml(str) {
  return String(str ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function showToast(message, type = 'info') {
  const container = document.getElementById('toast-container');
  if (!container) return;
  const toast = document.createElement('div');
  toast.className = `toast ${type}`;
  toast.textContent = message;
  container.appendChild(toast);
  setTimeout(() => toast.remove(), 3800);
}

function applyTheme(theme) {
  const resolved = theme === 'light' ? 'light' : 'dark';
  state.theme = resolved;
  document.documentElement.setAttribute('data-theme', resolved);
  const btn = document.getElementById('theme-toggle-btn');
  if (btn) btn.textContent = resolved === 'dark' ? 'Dark' : 'Light';
}

const smartConfig = {
  enabled: false,
  mode: 'video',
  format: 'mp4',
  quality: '1080',
};

let subscriptions = [];
let searchQuery = '';
let inspectedMedia = null;
let selectedFormatId = null;

function updateSmartPill() {
  const pill = document.getElementById('smart-mode-pill');
  const toggle = document.getElementById('smart-mode-toggle');
  if (toggle) toggle.checked = smartConfig.enabled;
  if (pill) {
    pill.textContent = smartConfig.enabled
      ? `Smart Mode: ${smartConfig.format.toUpperCase()} · ${smartConfig.mode === 'audio' ? 'Audio' : `${smartConfig.quality}p`}`
      : 'Smart Mode: Off';
  }
}

function statusPillClass(status) {
  switch (status) {
    case 'Completed': return 'pill-success';
    case 'Downloading':
    case 'Extracting':
    case 'Processing': return 'pill-accent';
    case 'Paused':
    case 'WaitingForNetwork':
    case 'Retrying': return 'pill-warning';
    case 'NeedsAttention':
    case 'Failed':
    case 'Cancelled': return 'pill-danger';
    default: return '';
  }
}

function renderDownloadList() {
  const listEl = document.getElementById('download-list');
  const badge = document.getElementById('nav-queue-badge');
  if (!listEl) return;

  const activeCount = state.queue.filter((j) =>
    ['Queued', 'Extracting', 'Downloading', 'Processing', 'Paused', 'WaitingForNetwork', 'Retrying'].includes(j.status)
  ).length;
  if (badge) {
    badge.textContent = String(activeCount);
    badge.classList.toggle('hidden', activeCount === 0);
  }

  const q = searchQuery.trim().toLowerCase();
  const filtered = q
    ? state.queue.filter((j) => (j.title || '').toLowerCase().includes(q) || (j.format_ext || '').toLowerCase().includes(q))
    : state.queue;

  if (filtered.length === 0) {
    listEl.innerHTML = `
      <div class="empty-state vdp-empty">
        <div style="font-size:16px;font-weight:600;margin-bottom:6px;">${q ? 'No matching downloads' : 'No downloads yet'}</div>
        <div class="muted">${q ? 'Try a different search term.' : 'Click <strong>+ Paste Link</strong> or paste a URL above to start downloading.'}</div>
      </div>
    `;
    return;
  }

  listEl.innerHTML = '';
  for (const job of filtered) {
    const pct = Math.max(0, Math.min(100, Number(job.progress || 0)));
    const row = document.createElement('div');
    row.className = 'vdp-row';
    const thumbHtml = job.thumbnail_url
      ? `<img src="${escapeHtml(job.thumbnail_url)}" alt="" loading="lazy" />`
      : '<span>Media</span>';
    const durBadge = job.duration_seconds ? `<span class="vdp-duration-badge">${formatDuration(job.duration_seconds)}</span>` : '';
    const sizeText = job.estimated_size ? formatBytes(job.estimated_size) : 'Unknown size';
    const speedText = job.status === 'Downloading' ? ` · ${formatSpeed(job.speed_bytes_per_sec)}` : '';

    row.innerHTML = `
      <div class="vdp-row-thumb-wrap">
        ${thumbHtml}
        ${durBadge}
      </div>
      <div class="vdp-row-main">
        <div class="vdp-row-title">${escapeHtml(job.title)}</div>
        <div class="vdp-row-meta">
          <span class="pill ${statusPillClass(job.status)}">${escapeHtml(job.status)} (${pct.toFixed(0)}%)</span>
          <span>${escapeHtml((job.format_ext || '').toUpperCase())} · ${escapeHtml(job.quality_label || '')} · ${escapeHtml(sizeText)}${escapeHtml(speedText)}</span>
        </div>
        <div class="progress-track">
          <div class="progress-fill" style="transform:scaleX(${pct / 100})"></div>
        </div>
        ${job.error_message ? `<div class="muted" style="color:var(--danger);font-size:11.5px;">${escapeHtml(job.error_message)}</div>` : ''}
      </div>
      <div class="vdp-row-actions"></div>
    `;

    const actionsEl = row.querySelector('.vdp-row-actions');
    const addBtn = (label, fn, cls = '') => {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = `btn btn-sm ${cls}`.trim();
      b.textContent = label;
      b.addEventListener('click', () => fn().catch((e) => showToast(e?.message || 'Action failed', 'error')));
      actionsEl.appendChild(b);
    };

    if (['Downloading', 'Queued', 'Extracting'].includes(job.status)) {
      addBtn('Pause', () => api.pauseDownload(job.id));
    }
    if (job.status === 'Paused') {
      addBtn('Resume', () => api.resumeDownload(job.id));
    }
    if (['Failed', 'Cancelled', 'NeedsAttention'].includes(job.status)) {
      addBtn('Retry', () => api.retryDownload(job.id));
    }
    if (job.status === 'Completed' && job.output_path) {
      addBtn('Open Folder', () => api.revealInFolder(job.output_path));
    }
    addBtn('Remove', async () => {
      if (!window.confirm('Remove this item from the list?')) return;
      await api.removeDownload(job.id);
    }, 'btn-danger');

    listEl.appendChild(row);
  }
}

function renderModalFormats() {
  const modeEl = document.getElementById('modal-mode-select');
  const formatEl = document.getElementById('modal-format-select');
  const qualityListEl = document.getElementById('modal-quality-list');
  const dlBtn = document.getElementById('modal-download-btn');
  if (!inspectedMedia || !modeEl || !formatEl || !qualityListEl) return;

  const isAudio = modeEl.value === 'audio';
  formatEl.innerHTML = isAudio
    ? '<option value="mp3">MP3</option><option value="m4a">M4A</option><option value="opus">Opus</option>'
    : '<option value="mp4">MP4</option><option value="mkv">MKV</option><option value="webm">WebM</option>';

  const formats = isAudio ? (inspectedMedia.audio_formats || []) : (inspectedMedia.video_formats || []);
  qualityListEl.innerHTML = '';
  if (formats.length === 0) {
    qualityListEl.innerHTML = '<div class="empty-state">No formats available.</div>';
    dlBtn.disabled = true;
    return;
  }

  if (!formats.some((f) => f.format_id === selectedFormatId)) {
    const best = formats.find((f) => f.is_best) || formats[0];
    selectedFormatId = best.format_id;
  }

  for (const fmt of formats) {
    const opt = document.createElement('button');
    opt.type = 'button';
    opt.className = `vdp-quality-option ${fmt.format_id === selectedFormatId ? 'selected' : ''}`;
    const sizeText = fmt.estimated_size ? formatBytes(fmt.estimated_size) : 'Unknown size';
    opt.innerHTML = `
      <span><strong>${escapeHtml(fmt.quality_label)}</strong> (${escapeHtml((fmt.ext || '').toUpperCase())})</span>
      <span class="muted">${escapeHtml(sizeText)}</span>
    `;
    opt.addEventListener('click', () => {
      selectedFormatId = fmt.format_id;
      renderModalFormats();
    });
    qualityListEl.appendChild(opt);
  }
  dlBtn.disabled = false;
}

async function handleUrl(url) {
  const cleanUrl = (url || '').trim();
  if (!cleanUrl) {
    showToast('Please enter or paste a valid URL.', 'warning');
    return;
  }

  if (smartConfig.enabled) {
    const savePath = state.settings.default_save_path;
    if (!savePath) {
      showToast('Set a default output folder in Preferences first.', 'warning');
      return;
    }
    try {
      showToast('Smart Mode: starting download...', 'info');
      const media = await api.inspectMedia(cleanUrl);
      const isAudio = smartConfig.mode === 'audio';
      await api.downloadNow({
        url: media.url,
        media_id: media.media_id || null,
        title: media.title || cleanUrl,
        media_mode: smartConfig.mode,
        format_id: isAudio ? 'bestaudio/best' : `bestvideo[height<=${smartConfig.quality}]+bestaudio/best[height<=${smartConfig.quality}]/best`,
        quality_label: isAudio ? 'Best Audio' : `${smartConfig.quality}p`,
        format_ext: smartConfig.format,
        save_path: savePath,
        thumbnail_url: media.thumbnail_url || null,
      });
      showToast('Download started.', 'success');
    } catch (err) {
      showToast(err?.message || 'Smart Mode download failed.', 'error');
    }
    return;
  }

  const modal = document.getElementById('format-modal');
  const titleEl = document.getElementById('format-modal-title');
  const metaEl = document.getElementById('modal-meta');
  const thumbEl = document.getElementById('modal-thumb');
  const savePathEl = document.getElementById('modal-save-path');
  const dlBtn = document.getElementById('modal-download-btn');

  titleEl.textContent = 'Inspecting link...';
  metaEl.textContent = cleanUrl;
  thumbEl.innerHTML = '';
  dlBtn.disabled = true;
  if (savePathEl) savePathEl.value = state.settings.default_save_path || '';
  modal.classList.remove('hidden');

  try {
    inspectedMedia = await api.inspectMedia(cleanUrl);
    selectedFormatId = null;
    titleEl.textContent = inspectedMedia.title || 'Untitled Media';
    metaEl.textContent = `${inspectedMedia.uploader || 'Unknown'} · ${formatDuration(inspectedMedia.duration_seconds)}`;
    if (inspectedMedia.thumbnail_url) {
      thumbEl.innerHTML = `<img src="${escapeHtml(inspectedMedia.thumbnail_url)}" alt="" />`;
    }
    renderModalFormats();
  } catch (err) {
    modal.classList.add('hidden');
    showToast(err?.message || 'Failed to inspect URL.', 'error');
  }
}

function renderSubscriptions() {
  const listEl = document.getElementById('subscriptions-list');
  if (!listEl) return;
  if (subscriptions.length === 0) {
    listEl.innerHTML = '<div class="empty-state">No subscriptions yet. Add a channel or playlist URL above.</div>';
    return;
  }
  listEl.innerHTML = '';
  for (const sub of subscriptions) {
    const row = document.createElement('div');
    row.className = 'list-row';
    row.innerHTML = `
      <div class="list-row-main">
        <div class="list-row-title">${escapeHtml(sub.title || sub.url)}</div>
        <div class="list-row-meta">${escapeHtml(sub.url)}</div>
      </div>
      <button class="btn btn-sm btn-danger" type="button">Unsubscribe</button>
    `;
    row.querySelector('button')?.addEventListener('click', () => {
      subscriptions = subscriptions.filter((s) => s.url !== sub.url);
      renderSubscriptions();
    });
    listEl.appendChild(row);
  }
}

async function bootstrap() {
  await initEventBridge();

  try {
    const settings = await api.getSettings();
    state.settings = { ...state.settings, ...settings };
    applyTheme(state.settings.theme || 'dark');
  } catch {
    applyTheme('dark');
  }

  try {
    state.queue = await api.getDownloadQueue();
  } catch {
    state.queue = [];
  }

  updateSmartPill();
  renderDownloadList();
  renderSubscriptions();

  // Tabs
  document.querySelectorAll('.vdp-tab').forEach((tab) => {
    tab.addEventListener('click', () => {
      const view = tab.dataset.view;
      document.querySelectorAll('.vdp-tab').forEach((t) => t.classList.toggle('active', t === tab));
      document.querySelectorAll('.vdp-view').forEach((v) => v.classList.toggle('active', v.id === `view-${view}`));
    });
  });

  // Paste Link & URL Input
  const urlInput = document.getElementById('url-input');
  document.getElementById('paste-link-btn')?.addEventListener('click', async () => {
    let url = urlInput?.value?.trim() || '';
    if (!url && navigator.clipboard?.readText) {
      try {
        url = (await navigator.clipboard.readText()).trim();
        if (url && urlInput) urlInput.value = url;
      } catch {
        // Clipboard permission denied
      }
    }
    if (!url) {
      urlInput?.focus();
      showToast('Paste a URL into the box and press Enter.', 'info');
      return;
    }
    await handleUrl(url);
  });

  urlInput?.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') {
      e.preventDefault();
      handleUrl(urlInput.value);
    }
  });

  // Smart Mode
  document.getElementById('smart-mode-toggle')?.addEventListener('change', (e) => {
    smartConfig.enabled = e.target.checked;
    updateSmartPill();
  });
  document.getElementById('smart-mode-pill')?.addEventListener('click', () => {
    document.getElementById('open-prefs-btn')?.click();
  });

  // Search
  document.getElementById('queue-search-input')?.addEventListener('input', (e) => {
    searchQuery = e.target.value;
    renderDownloadList();
  });

  // Toolbar queue controls
  document.getElementById('pause-all-btn')?.addEventListener('click', async () => {
    for (const j of state.queue) {
      if (['Downloading', 'Queued', 'Extracting'].includes(j.status)) {
        await api.pauseDownload(j.id).catch(() => {});
      }
    }
  });
  document.getElementById('resume-all-btn')?.addEventListener('click', async () => {
    for (const j of state.queue) {
      if (j.status === 'Paused') {
        await api.resumeDownload(j.id).catch(() => {});
      }
    }
  });
  document.getElementById('clear-completed-btn')?.addEventListener('click', async () => {
    await api.clearCompletedDownloads().catch(() => {});
    state.queue = await api.getDownloadQueue().catch(() => state.queue);
    renderDownloadList();
  });

  // Format Modal
  const formatModal = document.getElementById('format-modal');
  document.getElementById('modal-close-btn')?.addEventListener('click', () => formatModal.classList.add('hidden'));
  document.getElementById('modal-cancel-btn')?.addEventListener('click', () => formatModal.classList.add('hidden'));
  document.getElementById('modal-mode-select')?.addEventListener('change', renderModalFormats);
  document.getElementById('modal-browse-btn')?.addEventListener('click', async () => {
    const folder = await api.browseFolder().catch(() => null);
    if (folder) document.getElementById('modal-save-path').value = folder;
  });
  document.getElementById('modal-download-btn')?.addEventListener('click', async () => {
    if (!inspectedMedia) return;
    const mode = document.getElementById('modal-mode-select').value;
    const formats = mode === 'audio' ? inspectedMedia.audio_formats : inspectedMedia.video_formats;
    const fmt = (formats || []).find((f) => f.format_id === selectedFormatId);
    const savePath = document.getElementById('modal-save-path').value.trim();
    if (!fmt || !savePath) {
      showToast('Select a format and output folder.', 'warning');
      return;
    }
    const subVal = document.getElementById('modal-subtitles-select').value;
    try {
      await api.downloadNow({
        url: inspectedMedia.url,
        media_id: inspectedMedia.media_id || null,
        title: inspectedMedia.title,
        media_mode: mode,
        format_id: fmt.format_id,
        quality_label: fmt.quality_label,
        format_ext: fmt.ext,
        estimated_size: fmt.estimated_size || null,
        subtitles_enabled: subVal !== 'off',
        subtitle_language: subVal === 'off' ? 'en' : subVal,
        save_path: savePath,
        thumbnail_url: inspectedMedia.thumbnail_url || null,
      });
      formatModal.classList.add('hidden');
      if (urlInput) urlInput.value = '';
      showToast('Download started.', 'success');
    } catch (err) {
      showToast(err?.message || 'Failed to start download.', 'error');
    }
  });

  // Preferences Modal
  const prefsModal = document.getElementById('prefs-modal');
  document.getElementById('open-prefs-btn')?.addEventListener('click', () => {
    document.getElementById('prefs-save-path').value = state.settings.default_save_path || '';
    document.getElementById('prefs-smart-mode').value = smartConfig.mode;
    document.getElementById('prefs-smart-format').value = smartConfig.format;
    document.getElementById('prefs-smart-quality').value = smartConfig.quality;
    document.getElementById('prefs-parallel').value = String(state.settings.parallel_downloads || 2);
    prefsModal.classList.remove('hidden');
  });
  document.getElementById('prefs-close-btn')?.addEventListener('click', () => prefsModal.classList.add('hidden'));
  document.getElementById('prefs-cancel-btn')?.addEventListener('click', () => prefsModal.classList.add('hidden'));
  document.getElementById('prefs-browse-btn')?.addEventListener('click', async () => {
    const folder = await api.browseFolder().catch(() => null);
    if (folder) document.getElementById('prefs-save-path').value = folder;
  });
  document.getElementById('prefs-save-btn')?.addEventListener('click', async () => {
    state.settings.default_save_path = document.getElementById('prefs-save-path').value.trim();
    state.settings.parallel_downloads = Number(document.getElementById('prefs-parallel').value) || 2;
    smartConfig.mode = document.getElementById('prefs-smart-mode').value;
    smartConfig.format = document.getElementById('prefs-smart-format').value;
    smartConfig.quality = document.getElementById('prefs-smart-quality').value;
    await api.updateSettings(state.settings).catch(() => {});
    updateSmartPill();
    prefsModal.classList.add('hidden');
    showToast('Preferences saved.', 'success');
  });

  // Subscriptions
  document.getElementById('add-sub-btn')?.addEventListener('click', () => {
    const subInput = document.getElementById('sub-url-input');
    const url = subInput?.value?.trim();
    if (!url) return;
    if (!subscriptions.some((s) => s.url === url)) {
      subscriptions.unshift({ url, title: url });
      renderSubscriptions();
      if (subInput) subInput.value = '';
      showToast('Subscribed.', 'success');
    }
  });

  // Theme
  document.getElementById('theme-toggle-btn')?.addEventListener('click', async () => {
    const next = state.theme === 'dark' ? 'light' : 'dark';
    applyTheme(next);
    state.settings.theme = next;
    await api.updateSettings(state.settings).catch(() => {});
  });

  // Backend events
  [
    'download:queued', 'download:started', 'download:progress',
    'download:paused', 'download:resumed', 'download:processing',
    'download:completed', 'download:failed', 'download:cancelled',
  ].forEach((evt) => {
    onBackendEvent(evt, (job) => {
      if (!job?.id) return;
      const idx = state.queue.findIndex((j) => j.id === job.id);
      if (idx >= 0) state.queue[idx] = job;
      else state.queue.unshift(job);
      renderDownloadList();
    });
  });

  onBackendEvent('download:progress-batch', (batch) => {
    if (!Array.isArray(batch)) return;
    for (const snap of batch) {
      const job = state.queue.find((j) => j.id === snap.id);
      if (job) {
        job.progress = snap.progress;
        job.speed_bytes_per_sec = snap.speed_bytes_per_sec;
      }
    }
    renderDownloadList();
  });

  onBackendEvent('download:removed', ({ id }) => {
    state.queue = state.queue.filter((j) => j.id !== id);
    renderDownloadList();
  });

  onBackendEvent('queue:updated', (jobs) => {
    if (Array.isArray(jobs)) {
      state.queue = jobs;
      renderDownloadList();
    }
  });
}

document.addEventListener('DOMContentLoaded', bootstrap);
