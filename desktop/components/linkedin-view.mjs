import {button, element} from "./application-fields.mjs";
import {openLinkedInJobs} from "./linkedin-account.mjs";

export const linkedInPostingPath = /^\/jobs\/view\/(?:[^/]+-)?(\d{1,20})\/?$/;

export function linkedInPostingUrl(value) {
  const input = (value ?? "").trim();
  if (input.length > 4096 || /[\s\\\x00-\x1f\x7f]/u.test(input)) return "";
  let url;
  try { url = new URL(input); } catch { return ""; }
  const posting = linkedInPostingPath.exec(url.pathname);
  if (url.protocol !== "https:" || url.port || url.username || url.password ||
      !/^(?:(?:www|[a-z]{2})\.)?linkedin\.com$/u.test(url.hostname) || !posting) return "";
  return `https://www.linkedin.com/jobs/view/${posting[1]}`;
}

export function linkedInViewer({invoke, lang, input, search = false}) {
  const tr = (ru, en) => lang === "en" ? en : ru;
  const group = element("div", null, "actions");
  const status = element("small");
  status.setAttribute("aria-live", "polite");
  const open = button(search ? tr("Смотреть в LinkedIn", "Browse on LinkedIn")
    : tr("Открыть в LinkedIn", "Open in LinkedIn"), async () => {
    if (open.disabled) return;
    const target = typeof input === "function" ? input() : input;
    if (!search && !target) {
      status.className = "workspace-error";
      status.textContent = tr("Укажите ссылку на вакансию LinkedIn.", "Enter a LinkedIn posting URL.");
      return;
    }
    open.disabled = true;
    try {
      await openLinkedInJobs({invoke, lang, input: target,
        onStatus(message) { status.className = ""; status.textContent = message; },
        onError(message) { status.className = "workspace-error"; status.textContent = message; },
      });
    } finally {
      open.disabled = false;
    }
  });
  group.append(open, status);
  return group;
}
