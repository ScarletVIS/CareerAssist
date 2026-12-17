const modes = {
  public: ["Публичный поиск", "Public search"],
  account: ["Поиск через аккаунт", "Search with account"],
  recommendations: ["Рекомендации LinkedIn", "LinkedIn recommendations"],
};

function modeName(mode, lang) {
  return modes[mode ?? "public"][lang === "en" ? 1 : 0];
}

export function linkedInScheduleLabel(source, lang) {
  const mode = modeName(source.linkedinMode, lang);
  if (source.linkedinMode === "recommendations") return mode;
  return [mode, source.query ?? source.input].filter(Boolean).join(" · ");
}

// Both schedule editors use the same explicit opt-in. Changing the query or
// switching between a query and recommendations requires a separate queue.
export function appendLinkedInMode(form, lang) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const label = document.createElement("label");
  label.textContent = tr("Режим LinkedIn", "LinkedIn mode");
  const select = document.createElement("select");
  const help = document.createElement("small");
  label.append(select);
  form.append(label, help);

  function edit(source, query) {
    const recommendations = source?.linkedinMode === "recommendations";
    const choices = !source ? Object.keys(modes) : recommendations ? ["recommendations"] : ["public", "account"];
    select.replaceChildren(...choices.map(mode => {
      const option = document.createElement("option");
      option.value = mode;
      option.textContent = modeName(mode, lang);
      return option;
    }));
    select.value = source?.linkedinMode ?? "public";
    select.disabled = recommendations;
    select.onchange = () => {
      const suggested = select.value === "recommendations";
      query.parentElement.hidden = query.disabled = suggested;
      query.required = !suggested;
      const access = select.value === "public"
        ? tr("Поиск работает без входа в LinkedIn.", "Search runs without signing in to LinkedIn.")
        : tr("Войдите в LinkedIn в разделе «Настройки → Подключения → Площадки». CareerAssist будет загружать вакансии и описания через аккаунт в фоне, без окна браузера.",
          "Sign in to LinkedIn under Settings → Connections → Job sites. CareerAssist will load jobs and descriptions with your account in the background without opening a browser window.");
      const change = source ? tr("Для другого запроса или перехода между поиском и рекомендациями добавьте новый источник.",
        "Add a new source to change the query or switch between search and recommendations.") : "";
      help.textContent = [access, change].filter(Boolean).join(" ");
    };
    select.onchange();
  }
  return {select, edit};
}
