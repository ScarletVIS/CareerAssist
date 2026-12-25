import {button, element, field} from "./application-fields.mjs";
import {providerError} from "./ai-draft.mjs";
import {gmailPrivacy} from "./gmail.mjs";

export const unifiedSources = {telegram: "Telegram", geekjob: "GeekJob", getmatch: "getmatch", talanto: "Talanto"};

function choice(parent, text, checked, change) {
  const input = element("input");
  input.type = "checkbox";
  input.checked = checked;
  input.onchange = change;
  const label = element("label", null, "intake-choice");
  label.append(input, element("span", text));
  parent.append(label);
  return input;
}

export function unifiedFields({tr, invoke, isCurrent, lang}, form, rule, onChange) {
  const sourceGroup = element("fieldset", null, "apply-criteria");
  const list = element("div", null, "apply-source-options");
  sourceGroup.append(element("legend", tr("Источники вакансий", "Job sources")), list);
  const providers = Object.entries(unifiedSources).map(([key, name]) =>
    [key, choice(list, name, rule.providers.includes(key), onChange)]);
  const selected = () => providers.filter(([, input]) => input.checked).map(([key]) => key);
  const methods = element("fieldset", null, "apply-criteria apply-methods");
  methods.append(element("legend", tr("Способы отклика", "Application methods")));
  const gmail = choice(methods, tr("Письмо через Gmail", "Send via Gmail"), rule.gmail, onChange);
  const mail = element("div", null, "apply-method-details");
  const account = element("p", null, "application-summary-note");
  account.setAttribute("role", "status");
  const connect = button(tr("Разрешить отправку через Gmail", "Allow sending through Gmail"), () => readMailbox(true));
  const failure = element("p", null, "workspace-error");
  failure.setAttribute("role", "alert");
  mail.append(account, gmailPrivacy({invoke, lang}), connect, failure);
  methods.append(mail);
  const forms = choice(methods, tr("Формы на сайтах работодателей", "Employer website forms"), rule.forms, onChange);
  const websites = element("div", null, "apply-method-details");
  const origins = field(websites, tr("Разрешённые сайты, по одному HTTPS-адресу в строке",
    "Allowed sites, one HTTPS origin per line"), "textarea", {
    rows: 2, placeholder: "https://careers.example.com", value: rule.origins.join("\n"),
  });
  origins.oninput = onChange;
  websites.append(element("p", tr(
    "С пустым списком каждая форма требует подтверждения. Если добавить сайты, остальные будут пропущены.",
    "Leave the list empty to review every form. If you add sites, other sites will be skipped."), "application-summary-note"));
  const problem = element("p", null, "workspace-error");
  problem.setAttribute("role", "status");
  methods.append(websites, problem);
  form.append(sourceGroup, methods);

  let state, checking = false;
  async function readMailbox(connecting) {
    if (checking) return;
    checking = true;
    failure.textContent = "";
    if (connecting) onChange();
    try {
      state = connecting ? await invoke("gmail_connect", {send: true}) : await invoke("gmail_state");
    } catch (cause) {
      failure.textContent = providerError(cause, lang);
      state ??= {};
    } finally {
      checking = false;
      if (isCurrent()) onChange();
    }
  }

  function update(testing, delivery, saved) {
    mail.hidden = testing || !gmail.checked;
    websites.hidden = !forms.checked;
    if (!mail.hidden && !state && !checking) void readMailbox(false);
    const sender = state?.canSend && state.connected && state.email;
    account.textContent = checking ? tr("Проверяем Gmail…", "Checking Gmail…")
      : sender && saved.enabled && saved.gmail && sender !== saved.sender ? tr(
        `Аккаунт Gmail изменился. Чтобы отправлять письма с адреса ${sender}, сохраните правило заново.`,
        `Your Gmail account changed. Save the rule again to send from ${sender}.`)
      : sender ? tr(`Отправитель · ${sender}. К письму будет приложено резюме DOCX.`,
        `From · ${sender}. Your résumé will be attached as a DOCX file.`)
      : state?.signInAvailable === false ? tr("Вход через Google недоступен в этой сборке.", "Google sign-in is unavailable in this build.")
      : tr("В браузере разрешите чтение и отправку почты. Выбранный аккаунт будет использоваться и для проверки ответов.",
        "Allow reading and sending mail in your browser. The selected account will also be used to check for replies.");
    connect.hidden = !!sender || state?.signInAvailable === false;
    connect.disabled = checking;
    problem.textContent = !selected().length ? tr("Выберите хотя бы один источник.", "Choose at least one source.")
      : !gmail.checked && !forms.checked ? tr("Выберите способ отклика.", "Choose an application method.") : "";
    const messages = [];
    if (gmail.checked) messages.push(tr(
      "Письмо и резюме уйдут автоматически на адрес, явно указанный для отклика.",
      "The cover letter and résumé will be sent automatically to the email address explicitly listed for applications."));
    if (forms.checked) messages.push(origins.value.trim() ? tr(
      "Формы на разрешённых сайтах отправляются автоматически.", "Forms on allowed sites are submitted automatically.")
      : tr("Перед отправкой формы нужно подтверждение.", "All forms require your approval."));
    delivery.textContent = messages.join(" ");
    return Boolean(problem.textContent || (!testing && gmail.checked && (!sender || checking)));
  }

  return {
    update,
    values(testing) {
      return {
        providers: selected(), gmail: gmail.checked, forms: forms.checked,
        sender: gmail.checked && !testing ? state.email : "",
        origins: forms.checked ? origins.value.split(/\r?\n/u).map(site => site.trim()).filter(Boolean) : [],
      };
    },
  };
}

export function testModePanel(tr, toggle) {
  const panel = element("section", null, "card apply-test-mode");
  const heading = element("strong");
  heading.setAttribute("role", "status");
  const info = element("p", null, "application-summary-note");
  const error = element("p", null, "workspace-error");
  error.setAttribute("role", "alert");
  const copy = element("div");
  const counts = element("p", null, "application-summary-note");
  counts.hidden = true;
  copy.append(heading, info, counts, error);
  const control = button(null, toggle);
  panel.append(copy, control);
  panel.hidden = true;

  function update(active, busy) {
    panel.hidden = false;
    panel.className = "card apply-test-mode" + (active ? " is-active" : "");
    heading.textContent = active ? tr("Тестовый режим включён для всех правил", "Test mode is on for all rules")
      : tr("Тестовый режим без отправки", "Test mode without sending");
    info.textContent = active ? tr(
      "Включите нужные правила. Для новых вакансий проверим фильтры и адресатов без отправки. Результаты появятся в журнале. При выходе все правила приостановятся.",
      "Enable the rules to test. New jobs are checked for filters and recipients without sending. See the activity log for results. Leaving test mode pauses all rules.")
      : tr("Проверка новых вакансий без ИИ и отправки. При включении очистятся задания и подтверждения всех правил. Начатые отправки могут завершиться.",
        "Test new jobs without AI or delivery. Starting clears pending jobs and reviews for all rules. Submissions already in progress may finish.");
    control.disabled = busy;
    control.textContent = active ? tr("Завершить тест", "End test mode") : tr("Включить тестовый режим", "Start test mode");
  }
  function summary(result) {
    counts.hidden = !result;
    if (!result) return;
    const {queued, email, forms, manual, skipped} = result;
    counts.textContent = tr(
      `Gmail и сайты · Адресов ${email} · Ссылок на формы ${forms} · Вручную ${manual} · Пропущено ${skipped} · В очереди ${queued}`,
      `Gmail and websites · Email addresses ${email} · Form links ${forms} · Manual ${manual} · Skipped ${skipped} · Queued ${queued}`);
  }
  return {panel, update, error, summary};
}
