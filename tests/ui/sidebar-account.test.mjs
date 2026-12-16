import assert from "node:assert/strict";
import test from "node:test";
import {bindSidebarAccount} from "../../desktop/components/sidebar-account.mjs";
import {text} from "../../desktop/i18n.mjs";

function sidebar(getProfile) {
  const nodes = {};
  const byId = id => nodes[id] ??= {setAttribute(key, value) { this[key] = value; }};
  let lang = "ru";
  const account = bindSidebarAccount({byId, t: key => text(lang, key), async invoke(command) {
    assert.equal(command, "get_profile");
    return getProfile();
  }});
  return {nodes, refresh: account.refresh, changeLanguage(value) { lang = value; account.render(); }};
}

test("sidebar uses the saved first and last name and localizes the fallback and settings hint", async () => {
  let saved = {name: "  "};
  const {nodes, refresh, changeLanguage} = sidebar(() => saved);
  await refresh();
  assert.equal(nodes["profile-name"].textContent, "Профиль");
  assert.equal(nodes["profile-initials"].textContent, "П");
  changeLanguage("en");
  assert.equal(nodes["profile-name"].textContent, "Profile");
  assert.equal(nodes.settings.title, "Settings");
  saved = {name: " майя   Игоревна ", details: {familyName: " Лескова "}};
  await refresh();
  assert.equal(nodes["profile-initials"].textContent, "МЛ");
  assert.equal(nodes["profile-name"].textContent, "майя Игоревна Лескова");
  assert.equal(nodes.profile["aria-label"], "Profile · майя Игоревна Лескова");
  changeLanguage("ru");
  assert.equal(nodes.profile.title, "Профиль · майя Игоревна Лескова");
  assert.equal(nodes.settings.title, "Настройки");
  saved = {name: "Maya Reed"};
  await refresh();
  assert.equal(nodes["profile-initials"].textContent, "MR");
});

test("restoring a collection clears the previous name and ignores late reads", async () => {
  let finish;
  let saved = {name: "Maya"};
  const {nodes, refresh} = sidebar(() => saved);
  await refresh();
  assert.equal(nodes["profile-initials"].textContent, "M");
  saved = new Promise(resolve => { finish = resolve; });
  const previous = refresh();
  saved = {name: "", details: {familyName: "Шульц"}};
  const restored = refresh({reset: true});
  assert.equal(nodes["profile-name"].textContent, "Профиль");
  await restored;
  finish({name: "Old name"});
  await previous;
  assert.equal(nodes["profile-name"].textContent, "Шульц");
  assert.equal(nodes["profile-initials"].textContent, "Ш");
});
