// 前端 UI：声音、语速与朗读控制
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

const DEFAULT_HOTKEY = "Control+Backquote";
const DEFAULT_HOTKEY_LABEL = "Ctrl + `";

function shortcutLabel(combo) {
  return combo.replace(/Backquote/g, "`").replace(/Control/g, "Ctrl").split("+").join(" + ");
}

const VOICES = Object.fromEntries(
  (await invoke("get_voices")).map((voice) => [voice.key, voice]),
);

const el = {
  grid: document.getElementById("voice-grid"),
  text: document.getElementById("text"),
  speak: document.getElementById("btn-speak"),
  stop: document.getElementById("btn-stop"),
  status: document.getElementById("status"),
  rate: document.getElementById("rate"),
  rateNum: document.getElementById("rate-num"),
  hotkeyHint: document.getElementById("hotkey-hint"),
  hotkeyInput: document.getElementById("hotkey-input"),
  hotkeySet: document.getElementById("hotkey-set"),
  hotkeyDefault: document.getElementById("hotkey-default"),
  hotkeyHintText: document.getElementById("hotkey-hint-text"),
  permField: document.getElementById("perm-field"),
  permStatus: document.getElementById("perm-status"),
  permOpen: document.getElementById("perm-open"),
};

let selectedVoice = "suqing";

function renderVoices() {
  if (!VOICES[selectedVoice]) {
    selectedVoice = "suqing";
  }
  el.grid.innerHTML = "";
  for (const [key, v] of Object.entries(VOICES)) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = key === selectedVoice ? "active" : "";
    btn.dataset.key = key;
    btn.textContent = v.name;
    btn.addEventListener("click", () => {
      selectedVoice = key;
      renderVoices();
      saveConfig();
    });
    el.grid.appendChild(btn);
  }
}

function updateRateDisplay() {
  const r = parseFloat(el.rate.value);
  el.rateNum.textContent = r.toFixed(2);
}

function setStatus(text, kind) {
  const message = document.createElement("span");
  message.textContent = text;
  message.className = kind === "err" ? "err" : kind === "ok" ? "ok" : "";
  el.status.replaceChildren(message);
}

function updateSpeakButton() {
  el.speak.disabled = el.text.value.trim().length === 0;
}

function speakPayload(text) {
  const rate = Math.min(3, Math.max(1, parseFloat(el.rate.value)));
  return { text, voice: selectedVoice, rate };
}

async function speak(text) {
  el.speak.disabled = true;
  el.stop.disabled = false;
  setStatus("合成中…");
  try {
    await invoke("tts_speak", speakPayload(text));
  } catch (err) {
    setStatus(String(err), "err");
  } finally {
    el.speak.disabled = false;
  }
}

async function stopSpeak() {
  await invoke("tts_stop");
  setStatus("已停止");
}

async function saveConfig() {
  try {
    await invoke("set_config", {
      config: {
        voice: selectedVoice,
        rate: parseFloat(el.rate.value),
        hotkey: el.hotkeyInput.value || DEFAULT_HOTKEY,
      },
    });
  } catch (e) {
    // 配置保存失败不阻塞
  }
}

async function loadConfig() {
  try {
    const cfg = await invoke("get_config");
    if (cfg.voice) {
      selectedVoice = cfg.voice;
    }
    if (typeof cfg.rate === "number") {
      el.rate.value = Math.min(3, Math.max(1, cfg.rate));
    }
    if (cfg.hotkey) {
      el.hotkeyInput.value = cfg.hotkey;
      el.hotkeyHint.textContent = shortcutLabel(cfg.hotkey);
    }
  } catch (e) {
    // 使用默认
  }
  renderVoices();
  updateRateDisplay();
}

let recording = false;
function startRecording() {
  recording = true;
  el.hotkeyInput.classList.add("recording");
  el.hotkeyInput.value = "按下组合键…";
  el.hotkeyHintText.textContent = "按下新组合键（含 Ctrl/Cmd/Alt/Shift 和一个按键）";
  el.hotkeyInput.focus();
}

async function stopRecording(combo) {
  recording = false;
  el.hotkeyInput.classList.remove("recording");
  el.hotkeyInput.value = combo;
  el.hotkeyHint.textContent = shortcutLabel(combo);
  el.hotkeyHintText.textContent = `已生效：${shortcutLabel(combo)}`;
  try {
    await invoke("register_shortcut", { combo });
    await saveConfig();
  } catch (e) {
    el.hotkeyHintText.textContent = `注册失败：${e}`;
  }
}

function eventToCombo(e) {
  const parts = [];
  if (e.ctrlKey) parts.push("Control");
  if (e.metaKey) parts.push("Command");
  if (e.altKey) parts.push("Alt");
  if (e.shiftKey) parts.push("Shift");
  const key = e.key;
  if (["Control", "Meta", "Alt", "Shift"].includes(key)) return null;
  if (parts.length === 0) return null;
  let k = e.code === "Backquote" ? "Backquote" : key;
  if (k.length === 1) k = k.toUpperCase();
  parts.push(k);
  return parts.join("+");
}

el.hotkeySet.addEventListener("click", startRecording);
window.addEventListener(
  "keydown",
  (e) => {
    if (!recording) return;
    e.preventDefault();
    e.stopPropagation();
    const combo = eventToCombo(e);
    if (combo) stopRecording(combo);
  },
  true,
);
el.hotkeyDefault.addEventListener("click", async () => {
  el.hotkeyInput.value = DEFAULT_HOTKEY;
  el.hotkeyHint.textContent = DEFAULT_HOTKEY_LABEL;
  el.hotkeyHintText.textContent = `默认 ${DEFAULT_HOTKEY_LABEL}，已生效`;
  try {
    await invoke("register_shortcut", { combo: DEFAULT_HOTKEY });
    await saveConfig();
  } catch (e) {
    el.hotkeyHintText.textContent = `恢复失败：${e}`;
  }
});

async function checkPermission() {
  try {
    const res = await invoke("check_accessibility");
    if (res.granted) {
      el.permStatus.textContent = "已授权";
      el.permStatus.className = "perm-status ok";
      el.permOpen.disabled = true;
    } else {
      el.permStatus.textContent = "未授权，点击右侧去系统设置开启";
      el.permStatus.className = "perm-status err";
      el.permOpen.disabled = false;
    }
    if (!res.is_macos) {
      el.permField.style.display = "none";
    }
  } catch (e) {
    el.permField.style.display = "none";
  }
}

el.permOpen.addEventListener("click", async () => {
  try {
    await invoke("open_accessibility_settings");
  } catch (e) {
    el.permStatus.textContent = `打开失败：${e}`;
  }
});

el.text.addEventListener("input", updateSpeakButton);
el.speak.addEventListener("click", () => {
  const text = el.text.value.trim();
  if (text) speak(text);
});
el.stop.addEventListener("click", stopSpeak);
el.rate.addEventListener("input", () => {
  updateRateDisplay();
  saveConfig();
});

listen("tts-status", (ev) => {
  const { text, kind } = ev.payload;
  setStatus(text, kind);
});

await loadConfig();
updateSpeakButton();
await checkPermission();
