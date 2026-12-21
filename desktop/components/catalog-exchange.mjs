// Credentials stay in Rust. Consent to publish belongs to this window and account only.
const exchanges = new WeakMap();
export const defaultSite = "https://api.homeassistjob.com/api/v2";
let loginSequence = Date.now();

export function catalogStatus(invoke) {
  const state = exchanges.get(invoke);
  return {connected: Boolean(state?.account), enabled: Boolean(state?.enabled), email: state?.account?.email ?? ""};
}

export function needsSignIn(error) {
  const message = error instanceof Error ? error.message : String(error);
  return /^(Войдите в jobAssist повторно\.|Нужен повторный вход на сайт\.|Sign in to (jobAssist|the site) again\.)/u.test(message);
}

export function importVacancy(invoke, sessionId, row, skills = row.skills) {
  return invoke("catalog_import", {sessionId, remoteId:row.id,
    item:{id:null, title:row.title, company:row.company || "", skills},
    description:row.description || "", url:row.url || "", ...(row.publishedAt && {publishedAt:row.publishedAt})});
}

export function startCatalogExchange({invoke, onImported, onComplete}) {
  const state = catalogExchange(invoke);
  state.onImported = onImported;
  state.onComplete = onComplete;
  return state.prepareRestore;
}

export function catalogExchange(invoke) {
  if (exchanges.has(invoke)) return exchanges.get(invoke);
  let timer, pending, cursor, nextPage = 1, revision = 0;
  const authChanges = new Set();
  function track(change) {
    authChanges.add(change);
    return change.finally(() => authChanges.delete(change));
  }
  function setAccount(account) {
    state.account = account;
    state.lastSync = account?.lastSync ?? null;
    state.result = null;
  }

  const state = {
    account: null, enabled:false, running:false, result:null, error:null, lastSync:null,
    loginAttempt:null, loginError:null, signingOut:false,
    restoring:false, restoreError:null,
    async prepareRestore() {
      // A cancelled browser callback may still be revoking a late session.
      await Promise.all([state.stop(), state.cancelLogin(), ...authChanges]);
    },
    async restore({logoutError = null} = {}) {
      state.restoring = true;
      state.restoreError = state.error = state.loginError = null;
      state.disconnect();
      const request = revision;
      try {
        const account = await invoke("catalog_state");
        if (request === revision) {
          setAccount(account);
          state.error = logoutError;
        }
      } catch (error) {
        if (request === revision) state.restoreError = error;
      } finally {
        if (request === revision) {
          state.restoring = false;
          state.changed?.();
        }
      }
    },
    signInViaWebsite(lang) { return track(signInViaWebsite(lang)); },
    cancelLogin() {
      const attempt = state.loginAttempt;
      if (!attempt) return;
      state.loginAttempt = null;
      state.changed?.();
      return invoke("catalog_cancel_login", {attempt}).catch(() => {});
    },
    signOut() { return track(signOut()); },
    disconnect() {
      ++revision;
      setAccount(null);
      return state.stop();
    },
    stop() {
      clearTimeout(timer);
      state.enabled = false;
      state.changed?.();
      return pending;
    },
    enable() {
      if (!state.account || state.signingOut || state.running || state.enabled) return;
      if (state.v3Active?.()) {
        state.error = "Сначала остановите автообмен в каталоге вакансий v3. / Stop automatic exchange in vacancy catalog v3 first.";
        state.changed?.();
        return;
      }
      state.enabled = true;
      state.result = null;
      cursor = null;
      nextPage = 1;
      return state.sync();
    },
    sync() {
      if (!state.enabled || state.running) return pending;
      clearTimeout(timer);
      state.running = true;
      state.error = null;
      const account = state.account;
      const active = () => state.enabled && state.account === account;
      const result = {added:0, published:0, skipped:0, failed:0};
      state.changed?.();
      pending = run(account, active, result).catch(error => {
        // Rust removes an expired session even if exchange was paused mid-request.
        const expired = needsSignIn(error);
        if (state.account !== account || state.signingOut || (!state.enabled && !expired)) return;
        state.error = error;
        if (expired) state.disconnect();
        else if (cursor === null) state.enabled = false;
      }).finally(async () => {
        if (result.added) {
          try { await state.onImported?.(); }
          catch (error) { if (active()) state.error = error; }
        }
        if (state.account === account) state.result = result;
        if (active() && !state.error && !result.failed) {
          try {
            const when = await invoke("catalog_synced", {sessionId:account.sessionId});
            if (state.account === account) state.lastSync = when;
          } catch (error) {
            if (state.account === account && !state.signingOut) {
              state.error = error;
              if (needsSignIn(error)) state.disconnect();
            }
          }
        }
        state.running = false;
        if (active()) timer = setTimeout(state.sync, 5 * 60_000);
        state.changed?.();
        if ((active() && (result.added || result.published || result.failed || state.error))
            || (!state.account && needsSignIn(state.error))) {
          state.onComplete?.(result, state.error);
        }
      });
      return pending;
    },
  };
  exchanges.set(invoke, state);
  return state;

  async function signInViaWebsite(lang) {
    if (state.account || state.loginAttempt || state.signingOut) return;
    const request = ++revision;
    state.restoring = false;
    const attempt = ++loginSequence;
    state.loginAttempt = attempt;
    state.restoreError = state.loginError = state.error = null;
    state.changed?.();
    try {
      const account = await invoke("catalog_open_login", {attempt, lang});
      if (attempt !== state.loginAttempt) {
        try { await invoke("catalog_logout", {sessionId:account.sessionId}); }
        catch (logoutError) {
          // A failed local removal may have left the cancelled account on disk.
          if (request === revision) await state.restore({logoutError});
        }
        return;
      }
      setAccount(account);
    } catch (error) {
      if (attempt === state.loginAttempt) state.loginError = error;
    } finally {
      if (attempt === state.loginAttempt) {
        state.loginAttempt = null;
        await state.changed?.();
      }
    }
  }

  async function signOut() {
    const account = state.account;
    if (!account || state.signingOut) return;
    state.signingOut = true;
    state.error = null;
    try {
      const stopped = state.stop();
      // Revoke the local session now, even if an outstanding network request is slow.
      const [confirmed] = await Promise.all([
        invoke("catalog_logout", {sessionId:account.sessionId}), stopped,
      ]);
      if (state.account !== account) return;
      if (!confirmed) state.error = "Аккаунт отключён на устройстве. Не удалось подтвердить выход на сайте. / Signed out locally. Could not confirm sign-out on jobAssist.";
      state.disconnect();
    } catch (error) {
      // Local removal failed. Keep the account visible so the user can retry.
      if (state.account === account) state.error = error;
    } finally {
      state.signingOut = false;
      state.changed?.();
    }
  }

  async function run({sessionId}, active, result) {
    if (cursor === null) {
      const start = await invoke("catalog_outbox", {after:null});
      if (!active()) return;
      cursor = start.cursor;
    }
    // Bound the work per pass, including on sites with a long history.
    const seen = new Set();
    for (let i = 0; i < 5 && active(); i++) {
      const page = i === 0 ? 1 : nextPage;
      const response = await invoke("catalog_list", {sessionId, page});
      if (!active()) return;
      for (const row of response.items) {
        if (!active()) return;
        if (row.linked || seen.has(row.id)) continue;
        seen.add(row.id);
        if (row.localId == null && !row.skills.length) { result.skipped++; continue; }
        try {
          const saved = await importVacancy(invoke, sessionId, row);
          if (!saved.existing) result.added++;
        } catch (error) {
          result.failed++;
          if (needsSignIn(error)) throw error;
          if (active()) state.error = error;
        }
      }
      if (page >= response.lastPage) { nextPage = 1; break; }
      nextPage = i === 0 && nextPage <= response.lastPage ? Math.max(2, nextPage) : page + 1;
    }
    if (!active()) return;
    const batch = await invoke("catalog_outbox", {after:cursor});
    for (const item of batch.items) {
      if (!active()) return;
      // A failed or uncertain POST must be reviewed in the manual publisher.
      cursor = item.id;
      try {
        const receipt = await invoke("publish_vacancy", {sessionId, item, retry:false});
        if (!receipt.existing) result.published++;
      } catch (error) {
        result.failed++;
        throw error;
      }
    }
    cursor = batch.cursor;
  }
}
