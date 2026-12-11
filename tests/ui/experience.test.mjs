import {test} from "node:test";
import assert from "node:assert/strict";
import {collectSkills, experiencePeriod} from "../../desktop/components/experience.mjs";

test("период включает первый и последний календарные месяцы", () => {
  const now = new Date(2026, 11, 1);
  assert.equal(experiencePeriod({startMonth: "2024-09", ongoing: true}, "ru", now),
    "09.2024 — сейчас (2 года 4 месяца)");
  assert.equal(experiencePeriod({startMonth: "2024-02", endMonth: "2024-02"}, "en", now),
    "2024-02 — 2024-02 (1 month)");
  assert.equal(experiencePeriod({startMonth: "2024-02"}, "ru", now), "с 02.2024");
});

test("навык собирает источники из профиля, нескольких проектов и кейсов", () => {
  const skills = collectSkills({skills: ["SQL"]}, [
    {title: "Инженер", company: "Пример", skills: ["sql"]},
    {title: "Портал", skills: ["Rust", "SQL"]},
  ], [{title: "Поиск", skills: ["SQL"]}], {profile: "Профиль"}, "ru");
  assert.deepEqual(skills.map(item => item.name), ["Rust", "SQL"]);
  assert.deepEqual([...skills[1].sources], ["Профиль", "Инженер — Пример", "Портал", "Поиск"]);
});
