import {button, element} from "./application-fields.mjs";

export const applicationStates = ["planned", "applied", "interview", "offer", "closed"];

// Only explicit outcomes and stages classify the employer's reply.
function choices(text, current, reply) {
  function option(label, status, kind, stage = null) {
    const change = {status};
    let selected = status === current;
    if (kind) {
      change.reply = {kind, stage, note: reply?.note ?? ""};
      selected &&= kind === reply?.kind && stage === (reply.stage ?? null);
    }
    return {label, change, selected};
  }
  const statuses = applicationStates.map(state =>
    option(text[state], state, state === "offer" ? "offer" : null));
  const stages = Object.entries(text.stages).map(([stage, label]) => {
    // A clarification can belong to any stage, in either order of selection.
    if (reply?.kind === "question" || reply?.kind === "other") {
      return option(label, stage === "screening" ? "applied" : "interview", reply.kind, stage);
    }
    if (stage === "screening") return option(label, "applied", "received", stage);
    return option(label, "interview", stage === "assignment" ? "assignment" : "invitation", stage);
  });
  const active = current === "planned" && !reply ? "applied" : current;
  const kinds = text.replyKinds;
  const answers = [
    option(kinds.received, active, "received"),
    option(kinds.question, active, "question", reply?.stage),
    option(kinds.invitation, "interview", "invitation"),
    option(kinds.rejection, "closed", "rejection", reply?.stage),
    option(kinds.other, active, "other", reply?.stage),
  ];
  if (reply) answers.push({label: text.undoReply, change: {status: current, reply: {kind: "none"}}});
  return [[text.status, statuses], [text.stage, stages], [text.reply, answers]];
}

export function statusDropdown(text, item, reply, save) {
  const root = element("div", null, "application-status-menu");
  const trigger = button(text.changeStatus, toggle);
  trigger.className = "primary";
  const list = element("div", null, "application-status-options");
  list.id = "application-status-options";
  list.hidden = true;
  trigger.setAttribute("aria-controls", list.id);
  trigger.setAttribute("aria-expanded", "false");
  root.append(trigger, list);
  const controls = [];

  function close() {
    list.hidden = true;
    trigger.setAttribute("aria-expanded", "false");
    list.replaceChildren();
    controls.length = 0;
  }

  function toggle() {
    if (!list.hidden) return close();
    trigger.focus();
    for (const [title, options] of choices(text, item.status, reply)) {
      const group = element("div");
      group.setAttribute("role", "group");
      group.setAttribute("aria-label", title);
      group.append(element("h3", title));
      for (const {label, change, selected} of options) {
        const option = button(label, () => {
          close();
          trigger.focus();
          return save(change);
        });
        if (selected) option.setAttribute("aria-current", "true");
        group.append(option);
        controls.push(option);
      }
      list.append(group);
    }
    const bounds = trigger.getBoundingClientRect();
    const below = window.innerHeight - bounds.bottom;
    const above = below < 380 && bounds.top > below;
    list.dataset.direction = above ? "up" : "down";
    list.style.maxHeight = Math.max(100, (above ? bounds.top : below) - 12) + "px";
    list.hidden = false;
    list.scrollTop = 0;
    trigger.setAttribute("aria-expanded", "true");
  }

  // WebKit may blur the trigger before a pointer click reaches the option.
  list.onmousedown = event => event.preventDefault();
  root.onfocusout = event => {
    if (!root.contains(event.relatedTarget)) close();
  };
  root.onkeydown = event => {
    if (event.key === "Escape" && !list.hidden) {
      event.preventDefault();
      close();
      trigger.focus();
    } else if (["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) {
      event.preventDefault();
      if (list.hidden) toggle();
      const index = controls.indexOf(document.activeElement);
      const last = controls.length - 1;
      const next = event.key === "Home" ? 0 : event.key === "End" ? last
        : event.key === "ArrowUp" ? (index <= 0 ? last : index - 1)
        : index === last ? 0 : index + 1;
      controls[next].focus();
    }
  };
  return {element: root, trigger, close};
}
