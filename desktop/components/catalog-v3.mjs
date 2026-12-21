import {button, choiceField, element} from "./application-fields.mjs";
import {catalogExchange} from "./catalog-exchange.mjs";
import {catalogV3Exchange} from "./catalog-v3-exchange.mjs";
import {text} from "../i18n.mjs";
import {formatPayBasis} from "./fit.mjs";
import {vacancyFacts} from "./vacancy-cards.mjs";
import {scheduledProviderNames} from "./vacancy-providers.mjs";

export async function renderCatalogV3(context) {
  const {invoke, lang, content, toolbar, isCurrent, back} = context;
  const tr = (ru, en) => lang === "en" ? en : ru;
  const t = key => text(lang, key);
  const state = catalogV3Exchange(invoke);
  await state.refresh();
  if (!isCurrent()) return;
  if (!state.available) return back();
  const goBack = button(tr("К настройкам", "Back to settings"), back);
  goBack.className = "section-back";
  toolbar.replaceChildren(element("h1", t("catalogV3")), goBack);
  const panel = element("section", null, "catalog-panel");
  content.replaceChildren(panel);

  const account = element("section", null, "card workspace-form catalog-exchange");
  const controls = element("div", null, "catalog-connection");
  const heading = element("h2");
  const status = element("p");
  const error = element("p", null, "workspace-error");
  status.setAttribute("role", "status");
  error.setAttribute("role", "alert");
  const access = button("", () => state.connected || state.remembered || state.signingIn ? state.logout() : state.login(lang));
  const retry = button(tr("Повторить проверку", "Retry connection"), async () => {
    retry.disabled = true;
    try { await state.refresh(); }
    catch { state.error = "connection"; }
    finally { state.changed?.(); }
  });
  controls.append(heading, retry, access);
  account.append(controls, status, error);
  const cards = element("section", null, "catalog-panel");
  panel.append(account, cards);
  let screen;
  state.changed = () => {
    if (!isCurrent()) return;
    heading.textContent = state.connected ? tr("Вход выполнен", "Signed in") : tr("Вход в каталог", "Sign in to the catalog");
    retry.hidden = state.connected || !state.remembered;
    retry.disabled = state.changing;
    access.textContent = state.connected || state.remembered ? tr("Выйти из каталога", "Sign out of catalog")
      : state.signingIn ? tr("Отменить вход", "Cancel sign-in") : tr("Войти через сайт", "Sign in via website");
    access.disabled = state.changing;
    status.textContent = state.connected
      ? state.remembered
        ? tr("Вход сохранён на этом устройстве. После перезапуска публикацию нужно разрешить снова.",
          "Sign-in is saved on this device. Allow publishing again after restarting.")
        : tr("Вход действует до закрытия приложения. Не удалось сохранить его в системном хранилище.",
          "Sign-in lasts until you close the app. It could not be saved in the system keychain.")
      : state.remembered ? tr("Не удалось проверить сохранённый вход. Проверьте подключение и доступ к системному хранилищу.",
        "Could not verify your saved sign-in. Check your connection and system keychain.")
      : state.signingIn ? tr("Подтвердите вход в браузере.", "Confirm sign-in in your browser.")
      : tr("Войдите, чтобы просматривать и добавлять вакансии. Публикация и автообмен включаются отдельно.",
        "Sign in to browse and import vacancies. Publishing and automatic exchange require separate consent.");
    const errors = {
      unauthorized: tr("Сеанс истёк. Войдите снова.", "Session expired. Sign in again."),
      login_failed: tr("Не удалось войти через сайт. Попробуйте снова.", "Website sign-in failed. Try again."),
      login_timeout: tr("Время входа истекло. Попробуйте снова.", "Sign-in timed out. Try again."),
      login_cancelled: tr("Вход отменён.", "Sign-in cancelled."),
      stop_failed: tr("Автообмен остановлен на устройстве. Не удалось подтвердить отключение на сайте.",
        "Automatic exchange stopped on this device. The site did not confirm disconnection."),
      storage: tr("Не удалось удалить сохранённый вход. Отключите приложение в аккаунте на сайте.",
        "Could not remove the saved sign-in. Disconnect this app from your account on the website."),
      logout_unconfirmed: tr("Вы вышли на устройстве. Проверьте подключение в аккаунте на сайте.",
        "Signed out locally. Check connected apps in your account on the website."),
      consent_required: tr("Разрешите публикацию для этого сеанса.", "Allow publishing for this session."),
      v2_active: tr("Сначала остановите обмен jobAssist в настройках.", "Stop jobAssist exchange in Settings first."),
      cursor_expired: tr("Автообмен остановлен. Включите его снова для обновления каталога.",
        "Automatic exchange stopped. Enable it again to refresh the catalog."),
      rate_limited: tr("Слишком много запросов. Подождите пять минут.", "Too many requests. Wait five minutes."),
    };
    error.textContent = !state.error ? "" : errors[state.error] || (state.automatic
      ? tr("Не удалось синхронизировать. Повторим через пять минут.", "Sync failed. Retrying in five minutes.")
      : tr("Не удалось выполнить запрос. Попробуйте снова.", "Request failed. Try again."));
    if (!state.connected) {
      screen = null;
      cards.replaceChildren();
    } else if (!screen) {
      const active = screen = {};
      return renderCards({...context, isCurrent: () => isCurrent() && screen === active}, state, cards, active);
    } else screen.update();
  };
  await state.changed();
}

async function renderCards({invoke, lang, isCurrent, openIntake, afterImport}, state, panel, screen) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const t = key => text(lang, key);
  const providers = {...scheduledProviderNames, habr:tr("Хабр Карьера", "Habr Career")};
  // Keep the session controls usable even when a page of vacancies cannot be loaded.
  function region(className, {feedbackFirst = false} = {}) {
    const box = element("section", null, className);
    const error = element("p", "", "workspace-error");
    const status = element("p", null, "import-status");
    error.setAttribute("role", "alert");
    status.setAttribute("role", "status");
    if (feedbackFirst) panel.append(status, error, box);
    else panel.append(box, status, error);
    async function run(message, action, fallback) {
      if (!isCurrent() || box.inert) return;
      box.inert = true;
      error.textContent = "";
      status.textContent = message;
      try {
        const result = await action();
        if (isCurrent()) status.textContent = result ?? "";
      } catch (cause) {
        if (!isCurrent()) return;
        status.textContent = "";
        const code = cause instanceof Error ? cause.message : String(cause);
        if (code === "unauthorized") {
          state.expire();
        } else if (code === "consent_required") {
          await state.refresh().catch(() => {});
          if (isCurrent()) {
            state.error = "consent_required";
            state.changed?.();
          }
        } else if (code === "rate_limited") {
          error.textContent = tr("Слишком много запросов. Попробуйте через минуту.", "Too many requests. Try again in a minute.");
        } else if (["private_content", "invalid_card", "source_not_allowed", "stale_preview"].includes(code)) {
          if (box === share.box) clearPreview();
          error.textContent = {
            private_content: tr("В карточке обнаружены возможные контакты. Публикация заблокирована.",
              "Possible contact details detected. This vacancy cannot be shared."),
            invalid_card: tr("Проверьте обязательные поля, контакты и личные данные в карточке.",
              "Check the required fields and remove any personal data or contact details."),
            source_not_allowed: tr("Источник этой вакансии недоступен для обмена.", "This source is not eligible for sharing."),
            stale_preview: box === share.box
              ? tr("Вакансия изменилась. Проверьте карточку ещё раз.", "The vacancy changed. Preview it again.")
              : tr("Карточка изменилась или снята. Обновите каталог.", "The listing changed or was withdrawn. Refresh the catalog."),
          }[code];
        } else if (code === "import_failed") {
          error.textContent = tr("Не удалось сохранить вакансию. Проверьте совпадения в коллекции.",
            "Could not save this vacancy. Check for matches in your collection.");
        } else error.textContent = fallback;
      } finally { box.inert = false; }
    }
    return {box, status, error, run};
  }

  function address(url, id, action) {
    const paragraph = element("p", url, "catalog-address");
    paragraph.id = id;
    action.setAttribute("aria-describedby", id);
    return paragraph;
  }

  function showCard(container, card, action, reviewing) {
    const {source, url, title, company, publishedAt, description, skills, details} = card;
    const titleNode = element("h3", title);
    titleNode.id = reviewing ? "catalog-preview-title" : "catalog-title-" + card.id;
    const urlNode = address(url, reviewing ? "catalog-preview-url" : "catalog-url-" + card.id, action);
    action.setAttribute("aria-describedby", titleNode.id + " " + urlNode.id);
    container.append(titleNode, element("strong", company || t("vacancyNoCompany")), urlNode);
    if (publishedAt) container.append(element("small", tr("Дата публикации", "Published") + " · " + publishedAt));
    const facts = vacancyFacts({...details, requirements:details, source:providers[source]}, t, lang);
    container.append(facts);
    // Partial pay terms can be present even when the employer omits a figure.
    if (details.salary == null && details.salaryMin == null &&
        (details.currency || details.period || details.salaryNet || details.salaryBasisUnknown)) {
      const unit = {hour:tr("час", "hour"), month:tr("месяц", "month"), year:tr("год", "year")};
      const basis = formatPayBasis(details.salaryNet, lang, details.salaryBasisUnknown);
      container.append(element("small", [t("vacancyPay"), details.currency, unit[details.period], basis]
        .filter(Boolean).join(" · ")));
    }
    if (skills.length) {
      const tags = element("ul", null, "vacancy-skill-list");
      tags.setAttribute("aria-label", t("requiredSkills"));
      for (const name of skills) tags.append(element("li", name, "tag"));
      container.append(tags);
    }
    const narrative = element(reviewing ? "section" : "details", null, "vacancy-full-description");
    narrative.append(element(reviewing ? "strong" : "summary", tr("Описание вакансии", "Job description")),
      element("p", description || t("vacancyNoDescription")));
    container.append(narrative);
  }

  const share = region("card workspace-form catalog-exchange");
  const controls = element("div", null, "catalog-connection");
  const permission = button("", () => state.permission(!state.enabled));
  controls.append(element("h2", tr("Поделиться вакансией", "Share a vacancy")), permission);
  const policy = element("p", tr(
    "Пользователям каталога будут доступны название, компания, описание, навыки, условия, дата публикации, источник и ссылка. При ручной публикации проверьте каждую карточку перед отправкой. Разрешение действует до отключения, восстановления копии или выхода из приложения. Опубликованные вакансии останутся в каталоге.",
    "Catalog users can see the title, company, description, skills, terms, posting date, source and link. When publishing manually, review each vacancy first. Permission ends when you disable sharing, restore a backup or quit the app. Published vacancies stay in the catalog."));
  policy.id = "vacancy-sharing-policy";
  permission.setAttribute("aria-describedby", policy.id);
  const picker = element("div", null, "catalog-panel");
  const preview = element("div", null, "catalog-entry");
  let draft;
  function clearPreview() {
    draft = null;
    preview.replaceChildren();
    preview.hidden = true;
    share.status.textContent = share.error.textContent = "";
  }
  function review(vacancyId, card) {
    const confirm = element("input");
    confirm.type = "checkbox";
    const consent = element("label", null, "intake-choice");
    consent.append(confirm, element("span", tr(
      "У меня есть право делиться этой вакансией, в ней нет личных данных и контактов",
      "I have permission to share this vacancy and it contains no personal data or contact details")));
    const send = button(tr("Опубликовать вакансию", "Publish vacancy"), () => {
      if (state.enabled && draft?.confirm === confirm && confirm.checked) return publish(vacancyId, card);
    });
    send.className = "primary";
    send.disabled = true;
    confirm.onchange = () => { send.disabled = !state.enabled || !confirm.checked; };
    draft = {confirm, send};
    showCard(preview, card, send, true);
    preview.append(consent, send);
    preview.hidden = false;
  }
  function updatePermission() {
    const enabled = state.enabled;
    permission.disabled = state.changing;
    permission.textContent = enabled ? tr("Отключить публикацию", "Disable publishing")
      : tr("Разрешить на этот сеанс", "Allow for this session");
    if (draft) {
      if (!enabled) draft.confirm.checked = false;
      draft.send.disabled = !enabled || !draft.confirm.checked;
    }
  }
  updatePermission();
  clearPreview();
  const choose = button(tr("Выбрать из моих вакансий", "Choose from my vacancies"), () =>
    share.run(tr("Загружаем список…", "Loading choices…"), async () => {
      const jobs = await invoke("vacancy_choices");
      if (!isCurrent()) return;
      if (!jobs.length) return tr("В коллекции пока нет вакансий.", "Your collection is empty.");
      picker.replaceChildren();
      const select = choiceField(picker, tr("Вакансия", "Vacancy"),
        [["", tr("Выберите вакансию", "Choose a vacancy")],
          ...jobs.map(job => [String(job.id), [job.title, job.company, "#" + job.id].filter(Boolean).join(" · ")])], {lang});
      const check = button(tr("Проверить карточку", "Preview vacancy"), () => {
        const vacancyId = Number(select.value);
        if (!vacancyId) return;
        clearPreview();
        return share.run(tr("Проверяем карточку…", "Checking vacancy…"), async () => {
          const card = await invoke("catalog_v3_preview", {vacancyId});
          if (!isCurrent() || Number(select.value) !== vacancyId) return;
          review(vacancyId, card);
        }, tr("Не удалось проверить карточку.", "Could not preview the vacancy."));
      });
      check.disabled = true;
      select.onchange = () => { clearPreview(); check.disabled = !select.value; };
      picker.append(check);
    }, tr("Не удалось открыть коллекцию.", "Could not load your collection.")));
  picker.append(choose);
  share.box.append(controls, policy, element("small", tr("Поддерживаются hh.ru, Хабр Карьера, Greenhouse и Lever.",
    "Supports hh.ru, Habr Career, Greenhouse and Lever.")), picker, preview);

  const automatic = element("section", null, "card workspace-form catalog-exchange");
  const explanation = element("p", tr(
    "Каждые пять минут приложение добавляет новые вакансии из каталога в коллекцию и публикует только новые результаты поиска по расписанию на hh.ru, Greenhouse и Lever после включения обмена. Передаются только неизменённые данные источника — название, компания, описание, навыки, дата публикации и ссылка. Условия из редактора, архивные вакансии и вакансии с отправленными документами исключены. Разрешайте обмен, только если у вас есть право делиться ими и они не содержат личных данных или контактов. Автоматическая проверка может пропустить контакты.",
    "Every five minutes, the app imports new vacancies from the catalog and shares only new scheduled search results from hh.ru, Greenhouse and Lever saved after you enable exchange. Only unchanged source fields are shared — title, company, description, skills, publication date and link. Editable job terms, archived vacancies and jobs with sent documents are excluded. Only enable this if you have permission to share them and they contain no personal data or contact details. Automatic checks may miss contacts."));
  explanation.id = "catalog-v3-auto-policy";
  const consent = element("label", null, "intake-choice");
  const agreed = element("input");
  agreed.type = "checkbox";
  agreed.setAttribute("aria-describedby", explanation.id);
  consent.append(agreed, element("span", tr("Разрешаю автоматический обмен новыми вакансиями без проверки каждой карточки",
    "I allow automatic exchange of new vacancies without reviewing each one")));
  const actions = element("div", null, "actions");
  const toggle = button("", () => {
    if (state.automatic || agreed.checked) return state.automaticMode(!state.automatic);
  });
  const sync = button(tr("Синхронизировать сейчас", "Sync now"), () => state.sync());
  const summary = element("p");
  summary.setAttribute("role", "status");
  actions.append(toggle, sync);
  automatic.append(element("h2", tr("Автоматический обмен", "Automatic exchange")), explanation, consent, actions, summary);
  panel.append(automatic);
  agreed.onchange = updateAutomatic;
  function updateAutomatic() {
    const {automatic, changing, enabled, running, result} = state;
    if (!enabled || automatic) agreed.checked = false;
    consent.hidden = automatic;
    agreed.disabled = changing || !enabled;
    toggle.disabled = changing || (!automatic && (!enabled || !agreed.checked));
    toggle.textContent = automatic ? tr("Остановить автообмен", "Stop automatic exchange")
      : tr("Включить автообмен", "Enable automatic exchange");
    sync.hidden = !automatic;
    sync.disabled = changing || running || Date.now() < state.retryAt;
    summary.textContent = !enabled ? tr("Для автообмена сначала разрешите публикацию на этот сеанс.",
      "Allow publishing for this session before enabling automatic exchange.")
      : !automatic ? tr("Автообмен выключен.", "Automatic exchange is off.")
      : running ? tr("Идёт синхронизация…", "Syncing…")
      : result ? [tr("Добавлено", "Imported") + " " + result.imported, tr("Опубликовано", "Published") + " " + result.published,
        tr("Пропущено", "Skipped") + " " + result.skipped,
        result.more && tr("Остальные вакансии обработаем при следующей проверке.", "Remaining vacancies will be processed on the next sync.")].filter(Boolean).join(" · ")
      : tr("Автообмен включён.", "Automatic exchange is on.");
  }
  let lastResult = state.result;
  screen.update = () => {
    updatePermission();
    updateAutomatic();
    if (lastResult !== state.result) {
      lastResult = state.result;
      if (lastResult?.published || lastResult?.imported) void load([null]);
    }
  };
  updateAutomatic();

  function publish(vacancyId, card) {
    return share.run(tr("Публикуем…", "Publishing…"), async () => {
      const result = await invoke("catalog_v3_share", {vacancyId, card, confirmed:true});
      if (!isCurrent()) return;
      clearPreview();
      if (["created", "existing", "updated"].includes(result.status)) {
        void load([null]);
        return tr("Каталог подтвердил приём вакансии.", "The catalog confirmed receipt of the vacancy.");
      }
      return result.status === "review" ? tr("Нужна проверка совпадений.", "Possible duplicates need review.")
        : tr("Каталог отклонил вакансию.", "The catalog rejected this vacancy.");
    }, tr("Нет подтверждения публикации. Проверьте каталог или повторите отправку.",
      "Publication was not confirmed. Check the catalog or try again."));
  }

  const list = region("catalog-panel", {feedbackFirst:true});
  const header = element("div", null, "catalog-connection");
  header.append(element("h2", tr("Вакансии сообщества", "Community vacancies")),
    button(tr("Обновить", "Refresh"), () => load([null])));
  const entries = element("div", null, "import-cards");
  const pages = element("div", null, "actions catalog-pagination");
  list.box.append(header, pages, entries);
  function load(cursors) {
    return list.run(tr("Загружаем вакансии…", "Loading vacancies…"), async () => {
      const {data, nextCursor} = await invoke("catalog_v3_list", {cursor:cursors.at(-1)});
      if (!isCurrent()) return;
      const previous = button(tr("Назад", "Previous"), () => load(cursors.slice(0, -1)));
      const next = button(tr("Дальше", "Next"), () => load([...cursors, nextCursor]));
      previous.disabled = cursors.length === 1;
      next.disabled = !nextCursor;
      pages.replaceChildren(previous, element("span", tr("Страница ", "Page ") + cursors.length), next);
      entries.replaceChildren();
      for (const entry of data) {
        const {id, source, url} = entry;
        const card = element("article", null, "card catalog-entry");
        if (entry.details) {
          const add = button(tr("Добавить в коллекцию", "Add to collection"), () => list.run(
            tr("Добавляем вакансию…", "Adding vacancy…"), async () => {
              const result = await invoke("catalog_v3_import", {entry});
              await afterImport(result);
            }, tr("Не удалось открыть вакансию. Проверьте коллекцию и обновите каталог.",
              "Could not open the vacancy. Check your collection and refresh the catalog.")));
          showCard(card, entry, add, false);
          card.append(add);
          entries.append(card);
          continue;
        }
        const add = button(tr("Открыть форму добавления", "Open import form"), () => {
          if (state.automatic || state.running || state.changing) {
            list.error.textContent = tr("Сначала остановите автообмен v3 и дождитесь завершения обмена, чтобы не отправить эту вакансию повторно.",
              "Stop automatic exchange in v3 and wait for it to finish to avoid sharing this vacancy again.");
            return;
          }
          const v2 = catalogExchange(invoke);
          if (v2.enabled || v2.running) {
            list.error.textContent = tr("Сначала остановите обмен jobAssist в настройках, чтобы полная вакансия не попала на сайт.",
              "First stop jobAssist exchange in Settings to avoid posting the full vacancy to the site.");
            return;
          }
          // The Greenhouse board adapter uses the US API. EU postings, like Habr,
          // go through the single-page reader with its manual paste fallback.
          const singlePage = source === "habr" ||
            (source === "greenhouse" && new URL(url).hostname === "job-boards.eu.greenhouse.io");
          if (isCurrent()) openIntake(singlePage ? "company" : source, url);
        });
        card.append(element("h3", providers[source]), address(url, "catalog-url-" + id, add), add);
        entries.append(card);
      }
      if (!data.length) return tr("На этой странице нет вакансий.", "No vacancies on this page.");
    }, tr("Не удалось загрузить вакансии. Обновите каталог.", "Could not load vacancies. Refresh the catalog."));
  }
  await load([null]);
}
