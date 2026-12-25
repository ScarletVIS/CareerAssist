import {focusSelect, setSelectOptions, setSelectValue} from "./paged-select.mjs";
import {button, element, field} from "./application-fields.mjs";
import {configuredProviderOptions, providerError, providerNames} from "./ai-draft.mjs";
import {telegramCategories, telegramDirectory} from "./telegram-directory-data.mjs";
import {directoryIcon} from "./directory-icon.mjs";
import {providerIcon} from "./vacancy-cards.mjs";

const translate = lang => (ru, en) => lang === "en" ? en : ru;
const defaultBatchLimit = 20;

export function searchProfile(profile) {
  const role = profile.role.trim();
  const positions = (profile.details?.positions ?? []).map(item => item.title.trim()).filter(Boolean);
  const skills = profile.skills.map(skill => skill.trim()).filter(Boolean);
  return role || positions.length || skills.length ? {role, positions, skills} : null;
}

function disclosure(tr, options) {
  const provider = providerNames[options.provider];
  return tr(`${provider} получит профессиональный заголовок, желаемые должности и навыки, чтобы подобрать фразы для поиска.`,
    `${provider} will use your professional headline, desired roles and skills to suggest search phrases.`);
}

export function telegramSearchOffer({lang, aiPreferences, openDirectory, openProfile}, profile) {
  const tr = translate(lang);
  const ready = searchProfile(profile);
  const options = configuredProviderOptions(aiPreferences);
  const count = telegramDirectory.length;
  const panel = element("section", null, "card telegram-offer");
  const copy = element("div");
  copy.append(element("h2", tr("Автопоиск в Telegram", "Scheduled Telegram search")),
    element("p", tr(`В каталоге ${count} каналов с вакансиями. `, `Browse ${count} job channels. `) +
      (!ready ? tr("Укажите должность или навыки в профиле, и ИИ предложит фильтр для всех каналов.",
        "Add a role or skills to your profile to get an AI filter for all channels.")
        : options ? disclosure(tr, options)
          : tr("Настройте фильтр вручную или подключите ИИ для подбора по профилю.",
            "Set a filter manually or connect AI to suggest one from your profile."))));
  const action = !ready ? button(tr("Заполнить профиль", "Complete profile"), openProfile)
    : button(options ? tr("Подобрать фильтр с ИИ", "Suggest filter with AI") : tr("Настроить поиск", "Set up search"),
      () => openDirectory(options ? "suggest" : "all"));
  panel.append(copy, action);
  return panel;
}

const normalize = value => value.trim().toLowerCase().replaceAll("ё", "е");

function minor(label, onClick) {
  const action = button(label, onClick);
  action.className = "directory-minor";
  return action;
}

function telegramCategorySelect(lang, parent) {
  const tr = translate(lang);
  const category = element("select");
  const label = tr("Категория", "Category");
  category.setAttribute("aria-label", label);
  parent.append(category);
  const entries = Object.entries(telegramCategories).map(([key, names]) => [key, names[lang]]);
  setSelectOptions(category, [["", tr("Все категории", "All categories")], ...entries], {label, lang, value: ""});
  return category;
}

export function telegramDirectoryRow({channel, name, detail, disabled, checked, preview = true},
  {invoke, isCurrent, lang, previewError}) {
  const row = element("div", null, "directory-row directory-channel");
  const label = element("label");
  const check = Object.assign(element("input"), {type: "checkbox", value: channel, disabled, checked});
  const info = element("span");
  info.append(element("strong", name), element("small", detail));
  label.append(check, info);
  row.append(label);
  if (preview) {
    const link = element("a");
    link.href = `https://t.me/s/${channel}`;
    link.onclick = async event => {
      event.preventDefault();
      if (!isCurrent()) return;
      previewError.textContent = "";
      try {
        await invoke("open_telegram_directory_channel", {channel});
      } catch (cause) {
        if (isCurrent()) previewError.textContent = providerError(cause, lang);
      }
    };
    const badge = providerIcon("telegram");
    link.setAttribute("aria-label", `${badge.title} @${channel}`);
    link.append(badge, element("span", "@" + channel));
    row.append(link);
  }
  return {row, check};
}

export function createTelegramDirectory({lang, invoke, settings, aiPreferences, isCurrent, back,
  openProfile, openSettings, onAdded, mode, selectProvider, setBusy, showTelegram}) {
  const tr = translate(lang);
  const options = configuredProviderOptions(aiPreferences);
  const selected = new Set();
  const bulk = element("form", null, "workspace-form directory-form");
  const custom = element("form", null, "workspace-form directory-form");
  const categoryField = element("span", null, "directory-category");
  const category = telegramCategorySelect(lang, categoryField);
  let current, loading, failure, profile, connected, available, batch;
  let saving = false, selectedOnly = false;

  function showLoadState(container) {
    if (failure) {
      const alert = element("p", failure, "workspace-error");
      alert.setAttribute("role", "alert");
      container.replaceChildren(alert, minor(tr("Повторить", "Retry"), load));
    } else {
      const status = element("p", tr("Загрузка каналов…", "Loading channels…"), "scheduled-status");
      status.setAttribute("role", "status");
      container.replaceChildren(status);
    }
  }

  function load() {
    if (loading || connected) return loading;
    failure = null;
    showLoadState(bulk);
    showLoadState(custom);
    if (current) showLoadState(current.list);
    loading = Promise.all([invoke("scheduled_sources"), invoke("get_profile")]).then(async ([sources, data]) => {
      if (!isCurrent()) return;
      profile = searchProfile(data);
      connected = new Set(sources.filter(source => source.provider === "telegram")
        .map(source => source.query.toLowerCase()));
      available = telegramDirectory.filter(item => !isConnected(item));
      if (mode) for (const item of available) selected.add(item.channel);
      bulk.replaceChildren();
      custom.replaceChildren();
      batch = plan(bulk, false);
      plan(custom, true);
      if (current) showRows();
      if (mode === "suggest") await batch.generate();
    }).catch(cause => {
      if (!isCurrent()) return;
      failure = providerError(cause, lang);
      showLoadState(bulk);
      showLoadState(custom);
      if (current) showLoadState(current.list);
    }).finally(() => { loading = null; });
    return loading;
  }

  function isConnected({channel}) {
    return connected.has(`https://t.me/${channel}`);
  }

  function panel(own = false) {
    if (!failure) void load();
    return own ? custom : bulk;
  }

  function render({tools, rows, query = "", active, telegramTab}) {
    const term = normalize(query);
    const matches = telegramDirectory.filter(item =>
      normalize(`${item.name} @${item.channel} ${telegramCategories[item.category][lang]}`).includes(term));
    if (!telegramTab) {
      selectedOnly = false;
      setSelectValue(category, "");
      if (!term || !matches.length) {
        current = null;
        return;
      }
    }
    const list = element("div", null, "directory-telegram-results");
    const controls = element("div", null, "directory-telegram-tools");
    const previewError = element("p", null, "workspace-error");
    previewError.setAttribute("role", "alert");
    if (telegramTab) tools.append(controls);
    tools.append(previewError);
    rows.append(list);
    current = {list, controls, previewError, matches, rows, active, telegramTab, term};
    if (connected) showRows();
    else if (failure || loading) showLoadState(list);
    else return load();
    return loading;
  }

  function showRows() {
    const {list, controls, previewError, matches, rows, active, telegramTab, term} = current;
    const items = matches.filter(item => (!category.value || category.value === item.category) &&
      (!selectedOnly || selected.has(item.channel)));
    const own = button(null, () => {
      current.active = "own";
      selectProvider("own");
      own.focus({preventScroll: true});
    });
    own.className = "directory-row";
    own.setAttribute("data-provider", "own");
    own.setAttribute("aria-pressed", String(active === "own"));
    const logo = element("span", null, "directory-logo directory-logo-own");
    logo.append(directoryIcon("link"));
    own.append(logo, element("strong", tr("Свой канал", "Custom channel")),
      element("span", tr("По ссылке", "By URL"), "directory-row-type"), directoryIcon("right"));
    const select = minor(term || category.value ? tr("Выбрать найденные", "Select results") : tr("Выбрать все", "Select all"), () => {
      for (const item of items) if (!isConnected(item)) selected.add(item.channel);
      current.active = "telegram";
      selectProvider("telegram");
      showRows();
      focusSelect(category, {preventScroll: true});
    });
    const clear = minor(tr("Снять выбор", "Clear selection"), () => {
      selected.clear();
      selectedOnly = false;
      showRows();
      focusSelect(category, {preventScroll: true});
    });
    if (telegramTab) controls.replaceChildren(categoryField, select, clear);
    category.onchange = () => { showRows(); rows.scrollTop = 0; focusSelect(category, {preventScroll: true}); };

    function update() {
      select.disabled = !items.some(item => !isConnected(item) && !selected.has(item.channel));
      clear.disabled = !selected.size;
      batch.update();
    }

    const checks = [];
    const result = items.map((item, index) => {
      const {channel, name} = item;
      const disabled = isConnected(item);
      const detail = telegramCategories[item.category][lang] +
        (disabled ? tr(" · Уже подключён", " · Already connected") : "");
      const {row, check} = telegramDirectoryRow({channel, name, detail, disabled, checked: selected.has(channel)},
        {invoke, isCurrent, lang, previewError});
      checks.push(check);
      check.onchange = () => {
        if (check.checked) selected.add(channel);
        else selected.delete(channel);
        current.active = "telegram";
        selectProvider("telegram");
        if (selectedOnly && !check.checked) {
          selectedOnly = selected.size > 0;
          const top = rows.scrollTop;
          const next = showRows();
          rows.scrollTop = top;
          next[Math.min(index, next.length - 1)]?.focus({preventScroll: true});
        } else {
          update();
          check.focus({preventScroll: true});
        }
      };
      return row;
    });
    if (telegramTab && !term && !category.value && !selectedOnly) result.unshift(own);
    if (!result.length) result.push(element("p", tr("Каналы не найдены.", "No channels found."), "directory-empty"));
    list.replaceChildren(...result);
    update();
    return checks;
  }

  function plan(form, own) {
    let generating = false;
    if (!own && !available.length) {
      form.append(element("h3", tr("Все каналы уже подключены", "All channels are connected")),
        button(tr("Открыть расписания", "View schedules"), back));
      return {update() {}, generate() {}};
    }
    const count = element("h3");
    count.setAttribute("aria-live", "polite");
    const toggle = minor("", () => {
      selectedOnly = !selectedOnly;
      setSelectValue(category, "");
      showTelegram();
    });
    let url, name;
    if (own) {
      url = field(form, tr("Ссылка на публичный канал", "Public channel URL"), "input",
        {type: "url", required: true, placeholder: "https://t.me/example_jobs"});
      name = field(form, tr("Название поиска · необязательно", "Search name · optional"), "input",
        {maxLength: 120, placeholder: tr("Например, Бэкенд на удалёнке", "For example, Remote backend jobs")});
    } else {
      const selection = element("div", null, "directory-channel-line");
      selection.append(count, toggle);
      form.append(selection);
    }

    const phrases = element("div", null, "directory-channel-phrases");
    const line = element("div", null, "directory-channel-line");
    const label = element("label", tr("Фразы в тексте поста", "Phrases in post text"));
    const filter = Object.assign(element("textarea"), {maxLength: 200, rows: 2,
      id: own ? "directory-own-filter" : "directory-channels-filter", placeholder: "PHP | Laravel | Symfony",
      required: !own && Boolean(mode)});
    label.htmlFor = filter.id;
    const suggest = minor(tr("Подобрать с ИИ", "Suggest with AI"), generate);
    suggest.prepend(directoryIcon("spark"));
    line.append(label);
    if (options && profile) line.append(suggest);
    else if (!options) line.append(minor(tr("Настроить ИИ", "Set up AI"), openSettings));
    else line.append(minor(tr("Заполнить профиль", "Complete profile"), openProfile));
    const status = element("p", null, "scheduled-status");
    status.setAttribute("role", "status");
    phrases.append(line, filter, element("small", filter.required
      ? tr("Укажите хотя бы одну фразу. Разделяйте варианты знаком | с пробелами.",
        "Enter at least one phrase. Separate alternatives with a space on each side of |.")
      : tr("Подойдёт любая из фраз. Без фильтра попадут все посты.",
        "Any phrase can match. Leave blank to include all posts.")), status);
    form.append(phrases);
    const analysis = element("label", null, "directory-toggle");
    const analyze = Object.assign(element("input"), {type: "checkbox", checked: Boolean(options)});
    analysis.append(analyze, element("span", tr("Авторазбор постов с ИИ", "Analyze posts with AI")));
    if (options) form.append(analysis);
    const limits = element("div", null, "directory-pair");
    const interval = field(limits, tr("Интервал, мин", "Interval, min"), "input",
      {type: "number", min: 5, max: 10080, value: 60, required: true});
    const limit = field(limits, tr("Постов за разбор", "Posts per batch"), "input",
      {type: "number", min: 1, max: 100, value: defaultBatchLimit, required: true});
    const note = element("div", null, "directory-note");
    const explanation = element("span");
    note.append(directoryIcon("info"), explanation);
    analyze.onchange = () => {
      limit.parentElement.hidden = limit.disabled = !analyze.checked;
      const details = !analyze.checked
        ? tr("Посты останутся в локальной очереди до включения авторазбора.",
          "Posts will stay in the local queue until AI analysis is enabled.")
        : options.provider === "ollama"
          ? tr("Посты разберёт локальная модель Ollama.", "A local Ollama model will analyze matching posts.")
          : tr(`${providerNames[options.provider]} получит посты для разбора. Возможны расходы по тарифу.`,
            `${providerNames[options.provider]} will receive matching posts for analysis. Provider charges may apply.`);
      explanation.textContent = details + (profile && options ? " " + disclosure(tr, options) : "");
    };
    analyze.onchange();
    const error = element("p", null, "workspace-error");
    error.setAttribute("role", "alert");
    const save = element("button", null, "primary");
    save.type = "submit";
    const caption = element("span");
    save.append(directoryIcon("clock"), caption);
    form.append(limits, note, error, save);

    function update() {
      count.textContent = tr(`Выбрано каналов · ${selected.size}`, `Channels selected · ${selected.size}`);
      toggle.hidden = !selected.size;
      toggle.textContent = selectedOnly ? tr("Все каналы", "All channels") : tr("Показать выбранные", "Show selected");
      save.disabled = (!own && !selected.size) || generating || saving;
      suggest.disabled = generating || saving;
      caption.textContent = tr("Включить автопоиск", "Enable scheduled search") + (!own && selected.size ? ` · ${selected.size}` : "");
    }

    async function generate() {
      if (generating || saving || !isCurrent() || !options || !profile) return;
      generating = true;
      filter.readOnly = true;
      error.textContent = "";
      status.textContent = tr("Подбираем фразы по профилю…", "Generating phrases from your profile…");
      update();
      try {
        const result = await invoke("ai_telegram_search_filter", {...options, profile, language: lang});
        if (!isCurrent()) return;
        filter.value = result;
        status.textContent = tr("Проверьте фразы перед запуском.", "Review the phrases before starting.");
      } catch (cause) {
        if (!isCurrent()) return;
        status.textContent = "";
        error.textContent = providerError(cause, lang);
      } finally {
        generating = false;
        filter.readOnly = false;
        update();
      }
    }

    form.onsubmit = async event => {
      event.preventDefault();
      if (saving || save.disabled || !isCurrent()) return;
      const terms = filter.value.trim().replace(/[\r\n]+/g, " ");
      if (filter.required && !terms) {
        error.textContent = tr("Укажите фразы для поиска.", "Enter search phrases.");
        filter.focus();
        return;
      }
      let channels;
      if (own) {
        const match = /^https:\/\/t\.me\/(?:s\/)?([a-z][a-z0-9_]{4,31})\/?$/i.exec(url.value.trim());
        if (!match) {
          error.textContent = tr("Укажите ссылку на публичный канал Telegram.", "Enter a public Telegram channel URL.");
          url.focus();
          return;
        }
        channels = [{channel: match[1].toLowerCase(), name: name.value.trim()}];
      } else {
        channels = available.filter(item => selected.has(item.channel)).map(({channel, name}) => ({channel, name}));
      }
      saving = true;
      setBusy(true);
      error.textContent = "";
      update();
      try {
        const added = await invoke("add_telegram_sources", {channels, filter: terms,
          interval: Number(interval.value), limit: analyze.checked ? Number(limit.value) : defaultBatchLimit});
        for (const source of added) settings.setTelegramAnalysis(source.id, analyze.checked);
        if (!isCurrent()) return;
        if (added.length) onAdded(added.length);
        else error.textContent = tr("Каналы уже подключены. Настройки не изменились.",
          "Channels already connected. Existing settings were kept.");
      } catch (cause) {
        if (isCurrent()) error.textContent = providerError(cause, lang);
      } finally {
        saving = false;
        setBusy(false);
        update();
      }
    };
    update();
    return {update, generate};
  }

  return {render, panel};
}
