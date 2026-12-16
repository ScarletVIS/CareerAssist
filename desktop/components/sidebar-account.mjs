export function bindSidebarAccount({byId, invoke, t}) {
  const profile = byId("profile");
  const settings = byId("settings");
  const name = byId("profile-name");
  const initials = byId("profile-initials");
  let fullName = "";
  let request = 0;

  function render() {
    const label = t("profile");
    const display = fullName || label;
    const words = display.split(" ");
    const letters = words.length > 1 ? [words[0], words.at(-1)] : words;
    initials.textContent = letters.map(word => Array.from(word)[0]).join("").toUpperCase();
    name.textContent = display;
    profile.title = fullName ? `${label} · ${fullName}` : label;
    profile.setAttribute("aria-label", profile.title);
    settings.title = t("settings");
  }

  async function refresh({reset = false} = {}) {
    const current = ++request;
    if (reset) {
      fullName = "";
      render();
    }
    try {
      const user = await invoke("get_profile");
      if (current !== request) return;
      fullName = [user.name, user.details?.familyName].join(" ").trim().replace(/\s+/gu, " ");
    } catch (error) {
      if (current !== request) return;
      fullName = "";
      console.error(error);
    }
    render();
  }

  return {render, refresh};
}
