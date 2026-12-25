// The native recorder always returns a canonical 16 kHz, mono 16-bit PCM WAV.
const header = 44, bytesPerSecond = 32000;
export const voiceLimit = 600;
export const clock = seconds => Math.floor(seconds / 60) + ":" + String(seconds % 60).padStart(2, "0");

function bytes(base64) {
  const binary = atob(base64);
  const data = new Uint8Array(binary.length);
  for (let i = 0; i < data.length; i++) data[i] = binary.charCodeAt(i);
  return data;
}

export function joinVoice(previous, next) {
  if (!previous) return {audio: next.audio, seconds: next.seconds};
  const first = bytes(previous.audio), second = bytes(next.audio);
  const size = Math.min(header + voiceLimit * bytesPerSecond, first.length + second.length - header);
  const result = new Uint8Array(size);
  result.set(first);
  result.set(second.subarray(header, header + size - first.length), first.length);
  const view = new DataView(result.buffer);
  view.setUint32(4, size - 8, true);
  view.setUint32(40, size - header, true);
  let audio = "";
  // Only the last chunk may contain base64 padding.
  for (let i = 0; i < size; i += 24576) audio += btoa(String.fromCharCode(...result.subarray(i, i + 24576)));
  return {audio, seconds: Math.ceil((size - header) / bytesPerSecond), clipped: size < first.length + second.length - header};
}

export function createVoicePlayer({tr, onError}) {
  let active;
  function stop() {
    const item = active;
    if (!item) return;
    active = null;
    item.player?.pause();
    if (item.url) URL.revokeObjectURL(item.url);
    item.button.textContent = item.label;
  }
  async function play(button, load) {
    const same = active?.button === button;
    stop();
    if (same) return;
    const item = {button, label: button.textContent};
    active = item;
    button.textContent = tr("Стоп", "Stop");
    try {
      const audio = await load();
      if (item !== active) return;
      item.url = URL.createObjectURL(new Blob([bytes(audio)], {type: "audio/wav"}));
      item.player = new Audio(item.url);
      item.player.onended = () => { if (item === active) stop(); };
      await item.player.play();
    } catch {
      if (item === active) {
        stop();
        onError(tr("Не удалось воспроизвести запись.", "Could not play the recording."));
      }
    }
  }
  return {play, stop};
}
