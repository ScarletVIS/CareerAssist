import {button, choiceField, element} from "./application-fields.mjs";
import {catalogExchange} from "./catalog-exchange.mjs";
import {text} from "../i18n.mjs";
import {formatPayBasis} from "./fit.mjs";
import {vacancyFacts} from "./vacancy-cards.mjs";
import {scheduledProviderNames} from "./vacancy-providers.mjs";

export async function renderCatalogV3({invoke, lang, content, toolbar, isCurrent, back, openIntake, afterImport}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const t = key => text(lang, key);
  const providers = {...scheduledProviderNames, habr:tr("Хабр Карьера", "Habr Career")};
  const state = await invoke("catalog_v3_status");
  if (!isCurrent()) return;
  if (!state.available) return back();
  const goBack = button(tr("К настройкам", "Back to settings"), back);
  goBack.className = "section-back";
  toolbar.replaceChildren(element("h1", t("catalogV3")), goBack);
  const panel = element("section", null, "catalog-panel");
  content.replaceChildren(panel);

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
        if (code === "unauthorized" || code === "consent_required") {
          setEnabled(false);
          error.textContent = tr("Разрешите публикацию для этого сеанса.", "Allow publishing for this session.");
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
  const permission = button("", () => {
    const disable = state.enabled;
    return share.run(tr("Обновляем разрешение…", "Updating permission…"), async () => {
      if (disable) {
        try { await invoke("catalog_v3_disable"); }
        finally { setEnabled(false); }
      } else {
        await invoke("catalog_v3_enable", {consent:true});
        setEnabled(true);
      }
    }, disable ? tr("Отправка отключена на устройстве. Сервер не подтвердил отзыв разрешения.",
      "Sharing is off on this device. The server did not confirm revocation.")
      : tr("Не удалось разрешить публикацию. Попробуйте ещё раз.", "Could not enable publishing. Try again."));
  });
  controls.append(element("h2", tr("Поделиться вакансией", "Share a vacancy")), permission);
  const policy = element("p", tr(
    "Каждому читателю каталога будут доступны название, компания, описание, навыки, условия, дата публикации, источник и ссылка. Проверяйте каждую карточку перед отправкой. Разрешение действует до отключения, восстановления копии или выхода из приложения. Опубликованные вакансии останутся в каталоге.",
    "Anyone can see the title, company, description, skills, terms, posting date, source and link. Review each vacancy before sharing it. Permission ends when you disable sharing, restore a backup or quit the app. Published vacancies stay in the catalog."));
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
  function setEnabled(enabled) {
    state.enabled = enabled;
    permission.textContent = enabled ? tr("Отключить публикацию", "Disable publishing")
      : tr("Разрешить на этот сеанс", "Allow for this session");
    if (draft) {
      if (!enabled) draft.confirm.checked = false;
      draft.send.disabled = !enabled || !draft.confirm.checked;
    }
  }
  setEnabled(state.enabled);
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
