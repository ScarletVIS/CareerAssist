// One coordinator per window. Rust owns the credentials, cursors and consent.
import {catalogExchange} from "./catalog-exchange.mjs";

const sessions = new WeakMap();
const interval = 5 * 60_000;

export function catalogV3Exchange(invoke) {
  if (sessions.has(invoke)) return sessions.get(invoke);
  const v2 = catalogExchange(invoke);
  let timer, pending, login, change, revision = 0, statusRequest = 0;
  const state = {
    available:false, connected:false, remembered:false, enabled:false, automatic:false,
    running:false, changing:false, signingIn:false, error:null, result:null, retryAt:0,
    async refresh(afterLogin = false) {
      if (state.changing || (state.signingIn && !afterLogin)) return;
      const request = revision, serial = ++statusRequest;
      const status = await invoke("catalog_v3_status");
      if (revision !== request || serial !== statusRequest) return;
      state.available = status.available;
      if (!status.available || !status.connected) {
        clearSession(state.connected ? "unauthorized" : state.error);
        state.remembered = Boolean(status.available && status.remembered);
        return;
      }
      state.connected = true;
      state.remembered = Boolean(status.remembered);
      state.enabled = status.enabled;
      const resume = state.enabled && status.automatic;
      if (!resume) stopTimer();
      else if (v2.enabled || v2.running) {
        stopTimer();
        await invoke("catalog_v3_automatic", {enabled:false, consent:false});
        state.error = "v2_active";
      } else if (!state.automatic) {
        state.automatic = true;
        void state.sync();
      }
    },
    login(lang) {
      if (state.signingIn || state.connected || state.changing) return login;
      const request = ++revision;
      state.error = null;
      state.signingIn = true;
      state.changed?.();
      login = invoke("catalog_v3_login", {lang}).then(async () => {
        if (request !== revision) return;
        await state.refresh(true);
      }).catch(error => {
        if (request === revision) state.error = String(error);
      }).finally(() => {
        if (request === revision) state.signingIn = false;
        return state.changed?.();
      });
      return login;
    },
    logout() {
      const cancelledLogin = state.signingIn ? login : null;
      return transition(async () => {
        clearSession(null);
        try { await invoke("catalog_v3_logout"); }
        catch (cause) { state.error = String(cause) === "storage" ? "storage" : "logout_unconfirmed"; }
        await Promise.all([cancelledLogin, pending]);
      });
    },
    permission(enabled) {
      if (!state.connected) return;
      return transition(async () => {
        if (enabled) await invoke("catalog_v3_enable", {consent:true});
        else {
          stopTimer();
          await invoke("catalog_v3_disable");
          await pending;
        }
        state.enabled = enabled;
      });
    },
    automaticMode(enabled) {
      if (!state.connected || !state.enabled || state.automatic === enabled) return;
      return transition(async () => {
        if (enabled && Date.now() < state.retryAt) {
          state.error = "rate_limited";
          return;
        }
        if (enabled && (v2.enabled || v2.running)) {
          state.error = "v2_active";
          return;
        }
        if (!enabled) stopTimer();
        await invoke("catalog_v3_automatic", {enabled, consent:enabled});
        if (!enabled) await pending;
        state.automatic = enabled;
        state.result = null;
      });
    },
    sync() {
      if (!state.automatic || state.running || state.changing) return pending;
      if (Date.now() < state.retryAt) {
        schedule(state.retryAt - Date.now());
        return;
      }
      clearTimeout(timer);
      state.retryAt = 0;
      state.running = true;
      state.error = null;
      state.changed?.();
      pending = invoke("catalog_v3_sync").then(async result => {
        if (state.automatic) state.result = result;
        if (result.imported) await state.onImported?.();
      }).catch(error => {
        const code = String(error);
        if (code === "unauthorized" && state.connected) state.expire();
        else if (state.automatic) {
          state.error = code;
          if (code === "rate_limited") state.retryAt = Date.now() + interval;
          if (code === "cursor_expired") stopTimer();
          if (code === "consent_required") {
            stopTimer();
            state.enabled = false;
          }
        }
      }).finally(() => {
        state.running = false;
        if (state.automatic) schedule(interval);
        state.changed?.();
      });
      return pending;
    },
    expire() {
      ++revision;
      clearSession("unauthorized");
      state.changed?.();
    },
    async prepareRestore() {
      await change;
      if (state.connected || state.remembered || state.signingIn) await state.logout();
      await pending;
    },
  };
  function schedule(delay) {
    clearTimeout(timer);
    timer = setTimeout(state.sync, delay);
  }
  function stopTimer() {
    clearTimeout(timer);
    state.automatic = false;
  }
  function clearSession(reason) {
    stopTimer();
    state.signingIn = state.connected = state.remembered = state.enabled = false;
    state.error = reason;
    state.result = null;
  }
  function transition(task) {
    if (state.changing) return change;
    ++revision;
    state.changing = true;
    state.error = null;
    const wasAutomatic = state.automatic;
    change = task().catch(error => {
      if (String(error) === "unauthorized") state.expire();
      else {
        state.error = String(error);
        if (state.error === "rate_limited") state.retryAt = Date.now() + interval;
        // Never resume the timer after a stop or disable request failed.
        if (wasAutomatic && state.connected) {
          clearSession("stop_failed");
          return invoke("catalog_v3_logout").catch(() => {});
        }
      }
    }).finally(() => {
      state.changing = false;
      state.changed?.();
      if (!wasAutomatic && state.automatic) return state.sync();
      if (state.automatic && !state.running) schedule(interval);
    });
    state.changed?.();
    return change;
  }
  // Include transitions and in-flight work, so neither protocol can race
  // another version's high-water mark when turning on or off.
  v2.v3Active = () => state.automatic || state.running || state.changing;
  sessions.set(invoke, state);
  return state;
}
