// 前端 UI：引擎/声音/语速/朗读控制
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

const ENGINES = {
  "vits-zh": { name: "离线中文", desc: "本地朗读 · 无需联网" },
  edge: { name: "在线语音", desc: "微软音色 · 需要联网" },
};

const EDGE_VOICES = {
  xiaoxiao: { name: "晓晓" },
  xiaoyi: { name: "晓伊" },
};

const VITS_VOICES = {
  2: { name: "女声" },
  4: { name: "男声" },
};

const el = {
  engineGrid: document.getElementById("engine-grid"),
  grid: document.getElementById("voice-grid"),
  text: document.getElementById("text"),
  speak: document.getElementById("btn-speak"),
  stop: document.getElementById("btn-stop"),
  count: document.getElementById("char-count"),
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

let selectedEngine = "vits-zh";
let selectedVoice = "2";

function currentVoices() {
  return selectedEngine === "edge" ? EDGE_VOICES : VITS_VOICES;
}

function defaultVoiceForEngine(engine) {
  return engine === "edge" ? "xiaoxiao" : "2";
}

function renderEngines() {
  el.engineGrid.innerHTML = "";
  for (const [key, v] of Object.entries(ENGINES)) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = key === selectedEngine ? "active" : "";
    btn.dataset.key = key;
    btn.innerHTML = `${v.name}<span>${v.desc}</span>`;
    btn.addEventListener("click", () => {
      if (selectedEngine === key) return;
      selectedEngine = key;
      selectedVoice = defaultVoiceForEngine(key);
      renderEngines();
      renderVoices();
      saveConfig();
    });
    el.engineGrid.appendChild(btn);
  }
}

function renderVoices() {
  const voices = currentVoices();
  if (!voices[selectedVoice]) {
    selectedVoice = defaultVoiceForEngine(selectedEngine);
  }
  el.grid.innerHTML = "";
  for (const [key, v] of Object.entries(voices)) {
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
  el.status.innerHTML =
    kind === "err" ? `<span class="err">${text}</span>`
    : kind === "ok" ? `<span class="ok">${text}</span>`
    : text;
}

function updateCount() {
  el.count.textContent = `${el.text.value.length} 字`;
  el.speak.disabled = el.text.value.trim().length === 0;
}

function speakPayload(text) {
  const rate = Math.min(3, Math.max(1, parseFloat(el.rate.value)));
  if (selectedEngine === "edge") {
    const v = EDGE_VOICES[selectedVoice] ? selectedVoice : "xiaoxiao";
    const map = {
      xiaoxiao: { voice: "zh-CN-XiaoxiaoNeural", pitch: "-6Hz" },
      xiaoyi: { voice: "zh-CN-XiaoyiNeural", pitch: "-10Hz" },
    };
    return {
      text,
      engine: "edge",
      voice: map[v].voice,
      pitch: map[v].pitch,
      rate,
    };
  }
  return {
    text,
    engine: "vits-zh",
    voice: String(selectedVoice),
    pitch: "",
    rate,
  };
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
        engine: selectedEngine,
        voice: selectedVoice,
        rate: parseFloat(el.rate.value),
        hotkey: el.hotkeyInput.value || "Control+R",
      },
    });
  } catch (e) {
    // 配置保存失败不阻塞
  }
}

async function loadConfig() {
  try {
    const cfg = await invoke("get_config");
    if (cfg.engine && ENGINES[cfg.engine]) {
      selectedEngine = cfg.engine;
    }
    if (cfg.voice) {
      selectedVoice = cfg.voice;
    }
    if (typeof cfg.rate === "number") {
      el.rate.value = Math.min(3, Math.max(1, cfg.rate));
    }
    if (cfg.hotkey) {
      el.hotkeyInput.value = cfg.hotkey;
      el.hotkeyHint.textContent = cfg.hotkey;
    }
  } catch (e) {
    // 使用默认
  }
  renderEngines();
  renderVoices();
  updateRateDisplay();
}

let recording = false;
function startRecording() {
  recording = true;
  el.hotkeyInput.classList.add("recording");
  el.hotkeyInput.value = "按下组合键…";
  el.hotkeyHintText.textContent = "按下新组合键（含至少一个修饰键 Ctrl/Cmd/Alt/Shift + 字母/数字）";
  el.hotkeyInput.focus();
}

async function stopRecording(combo) {
  recording = false;
  el.hotkeyInput.classList.remove("recording");
  el.hotkeyInput.value = combo;
  el.hotkeyHint.textContent = combo;
  el.hotkeyHintText.textContent = `已生效：${combo}`;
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
  let k = key;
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
  el.hotkeyInput.value = "Control+R";
  el.hotkeyHint.textContent = "Control+R";
  el.hotkeyHintText.textContent = "默认 Ctrl+R，已生效";
  try {
    await invoke("register_shortcut", { combo: "Control+R" });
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

el.text.addEventListener("input", updateCount);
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
updateCount();
await checkPermission();
