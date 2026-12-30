const dot = document.getElementById('dot');
const stTxt = document.getElementById('stTxt');
const urlBox = document.getElementById('urlBox');
const sendBtn = document.getElementById('sendBtn');
const modeNote = document.getElementById('modeNote');
const smartToggle = document.getElementById('smartToggle');
const smartDesc = document.getElementById('smartDesc');
const notifyToggle = document.getElementById('notifyToggle');
const notifyDesc = document.getElementById('notifyDesc');

let activeTab = null;

function isYt(u) {
  try {
    const x = new URL(u);
    return /(^|\.)youtube\.com$|(^|\.)youtu\.be$/i.test(x.hostname);
  } catch {
    return false;
  }
}

function updateSmartText(on) {
  smartDesc.textContent = on
    ? 'ON — downloads immediately'
    : 'OFF — opens quality dialog';
}

function updateNotifyText(on) {
  notifyDesc.textContent = on
    ? 'ON — browser & YouTube alerts'
    : 'OFF — notifications muted';
}

async function init() {
  const manifestVer = chrome.runtime.getManifest().version;
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  activeTab = tab;
  const okUrl = tab?.url && isYt(tab.url);
  urlBox.textContent = okUrl ? tab.url : 'Open a YouTube video, Short, or playlist to download.';

  const stored = await chrome.storage.local.get({ smartMode: false, notifyCompleted: true });
  smartToggle.checked = !!stored.smartMode;
  updateSmartText(smartToggle.checked);
  notifyToggle.checked = stored.notifyCompleted !== false;
  updateNotifyText(notifyToggle.checked);

  chrome.runtime.sendMessage({ type: 'YOINK_HEALTH' }, (h) => {
    if (h?.connected) {
      dot.classList.add('on');
      stTxt.textContent = `Connected · ext v${manifestVer}`;
      if (typeof h.smart_mode === 'boolean') {
        smartToggle.checked = h.smart_mode;
        updateSmartText(h.smart_mode);
        chrome.storage.local.set({ smartMode: h.smart_mode });
      }
      modeNote.className = 'note ok';
      modeNote.textContent = 'Yoink desktop app is running.';
      sendBtn.disabled = !okUrl;
    } else {
      dot.classList.remove('on');
      stTxt.textContent = 'Yoink not running';
      modeNote.className = 'note';
      modeNote.textContent = 'Yoink is not running. Start the desktop app first.';
      sendBtn.disabled = true;
    }
  });
}

smartToggle.addEventListener('change', async () => {
  const enabled = smartToggle.checked;
  updateSmartText(enabled);
  chrome.runtime.sendMessage({ type: 'YOINK_SET_SMART', enabled }, async (res) => {
    if (res?.ok) {
      modeNote.className = 'note ok';
      modeNote.textContent = enabled
        ? 'Smart Mode ON — synced with Yoink.'
        : 'Smart Mode OFF — synced with Yoink.';
      return;
    }
    // Fallback: call local bridge directly in case service worker is stale
    try {
      const r = await fetch('http://127.0.0.1:47123/smart-mode', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ enabled }),
      });
      if (r.ok) {
        await chrome.storage.local.set({ smartMode: enabled });
        modeNote.className = 'note ok';
        modeNote.textContent = enabled
          ? 'Smart Mode ON — synced with Yoink.'
          : 'Smart Mode OFF — synced with Yoink.';
        return;
      }
    } catch {}
    smartToggle.checked = !enabled;
    updateSmartText(!enabled);
    modeNote.className = 'note';
    modeNote.textContent = res?.error || 'Could not update Smart Mode in Yoink.';
  });
});

notifyToggle.addEventListener('change', async () => {
  const enabled = notifyToggle.checked;
  updateNotifyText(enabled);
  await chrome.storage.local.set({ notifyCompleted: enabled });
  modeNote.className = 'note ok';
  modeNote.textContent = enabled
    ? 'Download notifications enabled.'
    : 'Download notifications muted.';
});

sendBtn.addEventListener('click', () => {
  if (!activeTab?.id || !activeTab?.url) return;
  chrome.tabs.sendMessage(activeTab.id, {
    type: 'YOINK_TRIGGER',
    url: activeTab.url,
  });
  window.close();
});

init();
