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
      if (!state.enabled) stopTimer();
      else if (!status.automatic || v2.enabled || v2.running) {
        // A publishing-only grant has no independent control in Settings.
        state.signingIn = false;
        await transition(() => disable(status.automatic ? "v2_active" : null));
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
    setExchange(enabled) {
      if (!state.connected || state.signingIn || state.automatic === enabled) return;
      return transition(async () => {
        if (!enabled) {
          await disable();
          await pending;
          return;
        }
        if (Date.now() < state.retryAt) {
          state.error = "rate_limited";
          return;
        }
        if (v2.enabled || v2.running) {
          state.error = "v2_active";
          return;
        }
        await invoke("catalog_v3_enable", {consent:true});
        state.enabled = true;
        try {
          await invoke("catalog_v3_automatic", {enabled:true, consent:true});
        } catch (error) {
          await disable();
          throw error;
        }
        state.automatic = true;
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
          if (code === "cursor_expired" || code === "consent_required") {
            return transition(() => disable(code));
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
      // A status read from the old collection can still be in flight at startup.
      ++statusRequest;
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
  async function disable(reason = null) {
    stopTimer();
    state.result = null;
    await invoke("catalog_v3_disable");
    state.enabled = false;
    if (state.connected) state.error = reason;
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
        // If revoking publication failed (including rollback), drop the session.
        if (state.enabled && state.connected) {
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
