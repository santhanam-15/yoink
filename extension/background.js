const YOINK_API = 'http://127.0.0.1:47123';

function isYouTubeUrl(url) {
  try {
    const u = new URL(url);
    return /(^|\.)youtube\.com$|(^|\.)youtu\.be$/i.test(u.hostname);
  } catch {
    return false;
  }
}

async function fetchJson(path, options = {}, timeoutMs = 4000) {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(new Error('Request timed out')), timeoutMs);
  try {
    const res = await fetch(`${YOINK_API}${path}`, {
      ...options,
      signal: ctrl.signal,
      headers: {
        'Content-Type': 'application/json',
        ...(options.headers || {}),
      },
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok) {
      throw new Error(data.error || `HTTP ${res.status}`);
    }
    return data;
  } catch (err) {
    if (err?.name === 'AbortError' || ctrl.signal.aborted) {
      throw new Error('Request timed out — Yoink desktop app took too long to respond.');
    }
    throw err;
  } finally {
    clearTimeout(timer);
  }
}

async function checkHealth() {
  try {
    const data = await fetchJson('/health', { method: 'GET' }, 3000);
    return { connected: true, ...data };
  } catch {
    return { connected: false, smart_mode: false, version: null };
  }
}

async function inspectUrl(url) {
  return fetchJson('/inspect', {
    method: 'POST',
    body: JSON.stringify({ url }),
  }, 45000);
}

async function sendAdd(payload) {
  return fetchJson('/add', {
    method: 'POST',
    body: JSON.stringify(payload),
  }, 10000);
}

let lastNotifSeq = null;
let lastBootId = null;
let pollTimer = null;

async function pollNotifications() {
  try {
    const stored = await chrome.storage.local.get({
      notifyCompleted: true,
      lastNotifSeq: null,
      lastBootId: null,
    });
    if (lastNotifSeq === null && typeof stored.lastNotifSeq === 'number') {
      lastNotifSeq = stored.lastNotifSeq;
    }
    if (lastBootId === null && typeof stored.lastBootId === 'number') {
      lastBootId = stored.lastBootId;
    }

    const sinceParam = lastNotifSeq === null ? 0 : lastNotifSeq;
    let data = await fetchJson(`/notifications?since=${sinceParam}`, { method: 'GET' }, 2500);
    const bootId = Number(data?.boot_id || 0);
    let seq = Number(data?.seq || 0);

    // If Yoink Desktop restarted (boot_id changed or seq reset), reset cursor and fetch current session items
    if ((lastBootId !== null && bootId && bootId !== lastBootId) || (lastNotifSeq !== null && seq < lastNotifSeq)) {
      lastNotifSeq = 0;
      lastBootId = bootId;
      data = await fetchJson('/notifications?since=0', { method: 'GET' }, 2500);
      seq = Number(data?.seq || 0);
    } else if (lastNotifSeq === null) {
      // Very first install/sync: baseline without replaying older history
      lastNotifSeq = seq;
      lastBootId = bootId;
      await chrome.storage.local.set({ lastNotifSeq: seq, lastBootId: bootId });
      return;
    }

    const items = Array.isArray(data?.items) ? data.items : [];
    if (items.length > 0 && stored.notifyCompleted !== false) {
      const ytTabs = await chrome.tabs.query({ url: 'https://*.youtube.com/*' }).catch(() => []);
      const iconUrl = chrome.runtime.getURL('icons/icon128.png');
      for (const item of items) {
        const fmt = item.format ? ` (${item.format})` : '';
        chrome.notifications.create(`yoink-done-${bootId}-${item.id || item.seq}`, {
          type: 'basic',
          iconUrl,
          title: 'Download Completed — Yoink',
          message: `${item.title || 'Media'}${fmt}`,
          priority: 1,
        }, () => {
          if (chrome.runtime.lastError) {
            console.warn('[Yoink] notification error:', chrome.runtime.lastError.message);
          }
        });
        for (const t of ytTabs) {
          if (t.id) {
            chrome.tabs.sendMessage(t.id, {
              type: 'YOINK_COMPLETED_NOTIFY',
              title: item.title || 'Media',
              format: item.format || '',
            }).catch(() => {});
          }
        }
      }
    }

    lastBootId = bootId;
    if (seq > lastNotifSeq || bootId !== stored.lastBootId) {
      lastNotifSeq = seq;
      await chrome.storage.local.set({ lastNotifSeq: seq, lastBootId: bootId });
    }
  } catch {
    // Desktop app not running
  }
}

function ensurePollLoop() {
  if (pollTimer) return;
  pollTimer = setInterval(pollNotifications, 4000);
}

chrome.runtime.onInstalled.addListener(() => {
  checkHealth();
  pollNotifications();
  ensurePollLoop();
  chrome.alarms.create('yoink-heartbeat', { periodInMinutes: 1 });
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({
      id: 'yoink-download',
      title: 'Download with Yoink',
      contexts: ['page', 'link', 'video'],
      documentUrlPatterns: ['https://*.youtube.com/*'],
    });
  });
});

chrome.runtime.onStartup.addListener(() => {
  checkHealth();
  pollNotifications();
  ensurePollLoop();
  chrome.alarms.create('yoink-heartbeat', { periodInMinutes: 1 });
});

chrome.alarms.onAlarm.addListener((alarm) => {
  if (alarm.name === 'yoink-heartbeat') {
    checkHealth();
    pollNotifications();
    ensurePollLoop();
  }
});

checkHealth();
pollNotifications();
ensurePollLoop();

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  if (info.menuItemId !== 'yoink-download' || !tab?.id) return;
  const targetUrl = info.linkUrl || info.pageUrl || tab.url;
  if (!isYouTubeUrl(targetUrl)) return;
  chrome.tabs.sendMessage(tab.id, {
    type: 'YOINK_TRIGGER',
    url: targetUrl,
  }).catch(() => {});
});

chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
  (async () => {
    try {
      if (msg.type === 'YOINK_HEALTH') {
        sendResponse(await checkHealth());
      } else if (msg.type === 'YOINK_SET_SMART') {
        const enabled = !!msg.enabled;
        try {
          const data = await fetchJson('/smart-mode', {
            method: 'POST',
            body: JSON.stringify({ enabled }),
          }, 2500);
          await chrome.storage.local.set({ smartMode: !!data.smart_mode });
          sendResponse({ ok: true, smart_mode: !!data.smart_mode });
        } catch (err) {
          sendResponse({ ok: false, error: err?.message || 'Failed to sync Smart Mode with Yoink.' });
        }
      } else if (msg.type === 'YOINK_INSPECT') {
        const data = await inspectUrl(msg.url);
        sendResponse({ ok: true, data });
      } else if (msg.type === 'YOINK_ADD') {
        const data = await sendAdd(msg.payload);
        sendResponse({ ok: true, data });
      } else {
        sendResponse({ ok: false, error: 'Unknown message type' });
      }
    } catch (err) {
      sendResponse({ ok: false, error: err?.message || 'Yoink desktop app is not running.' });
    }
  })();
  return true;
});
