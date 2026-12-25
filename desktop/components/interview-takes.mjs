import {setSelectDisabled, setSelectOptions} from "./paged-select.mjs";
import {button, element} from "./application-fields.mjs";
import {createDelivery} from "./interview-delivery.mjs";
import {clock} from "./rehearsal-voice.mjs";

function wavUrl(base64) {
  const binary = atob(base64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
  return URL.createObjectURL(new Blob([bytes], {type: "audio/wav"}));
}

export function createAnswerTakes({id, lang, tr, invoke, isCurrent, options, openSettings, onDelete, onBusy}) {
  const root = element("section", null, "interview-takes");
  const title = tr("Записи ответов", "Answer recordings");
  root.setAttribute("aria-label", title);
  root.hidden = true;
  const date = new Intl.DateTimeFormat(lang, {day: "numeric", month: "short", hour: "2-digit", minute: "2-digit"});
  const bar = element("div", null, "take-controls");
  const choiceField = element("span", null, "take-choices");
  const choices = element("select");
  choiceField.append(choices);
  choices.setAttribute("aria-label", title);
  const single = element("small");
  const play = button("", togglePlay);
  play.className = "take-play";
  const seek = element("input");
  seek.type = "range";
  seek.min = "0";
  seek.step = "0.1";
  seek.setAttribute("aria-label", tr("Позиция воспроизведения", "Playback position"));
  const time = element("small", null, "take-time");
  const question = element("small", null, "take-question");
  const transcript = element("p", null, "take-transcript");
  transcript.id = "take-transcript";
  const reveal = button(tr("Расшифровка", "Transcript"), () => showText(transcript.hidden));
  reveal.setAttribute("aria-controls", transcript.id);
  const error = element("small", null, "workspace-error");
  error.setAttribute("role", "alert");
  error.id = "take-error";

  const dialog = element("dialog", null, "take-confirmation");
  const heading = element("h2", tr("Удалить запись ответа?", "Delete answer recording?"));
  heading.id = "take-confirm-title";
  dialog.setAttribute("aria-labelledby", heading.id);
  dialog.onkeydown = event => event.stopPropagation();
  const cancel = button(tr("Отмена", "Cancel"), () => dialog.close());
  const confirm = button(tr("Удалить запись", "Delete recording"), remove);
  const actions = element("footer");
  actions.append(cancel, confirm);
  dialog.append(heading, element("p", tr("Запись, расшифровка и разбор подачи удалятся. Текст в редакторе останется.",
    "This recording, transcript and delivery feedback will be deleted. The text in the editor will stay.")), actions);
  const discard = button("", () => {
    stop();
    dialog.showModal();
    cancel.focus();
  });
  discard.className = "take-delete";
  discard.title = tr("Удалить запись ответа", "Delete answer recording");
  discard.setAttribute("aria-label", discard.title);

  const selections = new Map();
  let scope, current, active, closed = false, disabled = false, deleting = false, revision = 0;
  const retry = button(tr("Загрузить записи ещё раз", "Retry loading recordings"),
    () => bind(scope.index, scope.path, scope.count));
  const alive = () => !closed && isCurrent();

  const delivery = createDelivery({id, lang, tr, invoke, isCurrent: alive, options, openSettings,
    playFrom(seconds) {
      seek.value = String(seconds);
      seek.oninput();
      if (!active?.playing) return togglePlay();
    },
  });
  bar.append(choiceField, single, play, seek, time, reveal, delivery.toggle, discard);
  root.append(question, bar, transcript, delivery.root, error, retry, dialog);

  function showText(open) {
    transcript.hidden = !open;
    reveal.setAttribute("aria-expanded", String(open));
  }

  function sync(locked = disabled) {
    disabled = locked;
    const busy = disabled || deleting;
    if (busy && active) stop();
    for (const control of [play, seek, discard, reveal]) control.disabled = busy || !current;
    retry.disabled = busy;
    setSelectDisabled(choices, busy);
    delivery.sync(busy || !current);
    const playing = Boolean(active?.playing);
    play.setAttribute("data-playing", String(playing));
    play.title = playing ? tr("Приостановить воспроизведение", "Pause playback") : tr("Прослушать ответ", "Play answer");
    play.setAttribute("aria-label", play.title);
    play.setAttribute("aria-busy", String(Boolean(active?.loading)));
    if (active?.loading) play.disabled = true;
  }

  function position(seconds) {
    if (!current) return;
    seek.value = String(seconds);
    time.textContent = clock(Math.floor(seconds)) + " / " + clock(current.seconds);
    seek.setAttribute("aria-valuetext", time.textContent);
  }

  seek.oninput = () => {
    const target = Number(seek.value);
    if (active?.player?.readyState) active.player.currentTime = target;
    position(target);
  };

  function stop() {
    const previous = active;
    active = null;
    previous?.player?.pause();
    if (previous?.url) URL.revokeObjectURL(previous.url);
    position(0);
    sync();
  }

  async function togglePlay() {
    if (!alive() || play.disabled || !current) return;
    if (active?.playing) {
      active.player.pause();
      active.playing = false;
      sync();
      return;
    }
    error.textContent = "";
    const task = active ?? {};
    active = task;
    const valid = () => alive() && active === task;
    function fail() {
      if (!valid()) return;
      stop();
      error.textContent = tr("Не удалось воспроизвести запись. Попробуйте ещё раз.",
        "Could not play this recording. Try again.");
    }
    task.loading = true;
    sync();
    try {
      if (!task.player) {
        const audio = await invoke("interview_take_audio", {id, recordingId: current.recordingId});
        if (!valid()) return;
        task.url = wavUrl(audio);
        const player = task.player = new Audio(task.url);
        player.onloadedmetadata = () => {
          if (!valid()) return;
          if (Number.isFinite(player.duration)) seek.max = String(player.duration);
          player.currentTime = Number(seek.value);
        };
        player.ontimeupdate = () => { if (valid()) position(player.currentTime); };
        player.onended = () => { if (valid()) stop(); };
        player.onerror = fail;
      }
      await task.player.play();
      if (!valid()) return;
      task.playing = true;
      task.loading = false;
      sync();
    } catch {
      fail();
    }
  }

  function select(row) {
    stop();
    current = row;
    delivery.bind(row);
    retry.hidden = true;
    showText(false);
    error.textContent = transcript.textContent = question.textContent = "";
    question.hidden = !row?.path.length;
    sync();
    if (!row) {
      seek.value = seek.max = "0";
      seek.setAttribute("aria-valuetext", "");
      time.textContent = choices.title = single.title = "";
      return;
    }
    const {path, createdAt, seconds} = row;
    bar.hidden = root.hidden = false;
    choices.title = single.title = date.format(createdAt * 1000);
    single.textContent = tr("Запись", "Recording");
    if (path.length) question.textContent = tr("Уточнение · ", "Follow-up · ") + path.join(" › ");
    transcript.textContent = row.transcript;
    seek.max = String(seconds);
    position(0);
  }

  function failed(request) {
    if (request !== revision || !alive()) return;
    error.textContent = tr("Не удалось загрузить записи.", "Could not load recordings.");
    retry.hidden = root.hidden = false;
  }

  async function read(recordingId) {
    const request = ++revision;
    selections.set(scope.key, recordingId);
    select(null);
    try {
      const row = await invoke("interview_take_get", {id, recordingId});
      if (request === revision && alive()) select(row);
    } catch {
      failed(request);
    }
  }
  choices.onchange = () => read(Number(choices.value));

  async function bind(index, path, count, saved) {
    const request = ++revision;
    const key = JSON.stringify([index, ...path]);
    scope = {key, index, path, count};
    root.hidden = bar.hidden = true;
    select(null);
    if (!count) return;
    if (saved) selections.set(key, saved.recordingId);
    if (saved && count === 1) {
      choiceField.hidden = true;
      single.hidden = false;
      return select(saved);
    }
    const load = (query, before, selected) =>
      invoke("interview_take_options", {id, index, path, lang, query, before, selected});
    const entry = ({value, label}) => [value, label];
    try {
      const first = await load("", null, selections.get(key) ?? null);
      if (!alive() || request !== revision || !first.items.length) return;
      const source = first.more ? {
        before: first.before,
        async load(query, before) {
          const page = await load(query, before, query ? null : first.selected);
          return {entries: page.items.map(entry), before: page.before, more: page.more};
        },
      } : undefined;
      choiceField.hidden = first.items.length < 2;
      single.hidden = !choiceField.hidden;
      setSelectOptions(choices, first.items.map(entry), {label: title, lang, value: first.selected, source});
      if (saved && saved.recordingId === first.selected) return select(saved);
      return read(first.selected);
    } catch {
      failed(request);
    }
  }

  async function remove() {
    if (!alive() || disabled || deleting || !current) return;
    const {recordingId} = current;
    dialog.close();
    deleting = true;
    sync();
    onBusy(true);
    try {
      await invoke("interview_take_delete", {id, recordingId});
      if (!alive()) return;
      selections.delete(scope.key);
      onDelete(recordingId);
      await bind(scope.index, scope.path, scope.count - 1);
    } catch {
      if (alive()) error.textContent = tr("Не удалось удалить запись. Попробуйте ещё раз.",
        "Could not delete this recording. Try again.");
    } finally {
      deleting = false;
      if (alive()) {
        onBusy(false);
        sync();
        if (current) play.focus();
      }
    }
  }

  function close() {
    closed = true;
    stop();
    if (dialog.open) dialog.close();
  }
  return {root, bind, sync, stop, close};
}
