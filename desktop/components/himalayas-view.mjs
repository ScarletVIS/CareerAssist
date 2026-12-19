import {button, element} from "./application-fields.mjs";
import {providerError} from "./ai-draft.mjs";

const posting = /^(https:\/\/himalayas\.app\/companies\/[\w-]+\/jobs\/[\w-]+)\/?(?:[?#][^\s\\]*)?$/u;

export function appendHimalayasLink(container, {url, lang, invoke}) {
  const source = posting.exec(url)?.[1];
  if (!invoke || !source) return;
  const group = element("div", null, "actions");
  const error = element("small", null, "workspace-error");
  error.setAttribute("role", "alert");
  const open = button(lang === "en" ? "Open on Himalayas" : "Открыть на Himalayas", async () => {
    if (open.disabled) return;
    open.disabled = true;
    error.textContent = "";
    try {
      await invoke("open_himalayas_job", {url: source});
    } catch (cause) {
      error.textContent = providerError(cause, lang);
    } finally {
      open.disabled = false;
    }
  });
  open.title = source;
  group.append(open, error);
  container.append(group);
}
