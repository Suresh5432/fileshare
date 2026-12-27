// The transfer the page shows, and the ones before it, without the DOM. The list lives
// in the open page only, so it keeps no file names: `file-history.js` does.
import { timeLeft } from "./format.js";
import { formatBytes } from "./sharely-link-core.js";

/// `onDone({ direction, size, time })` hears of each that completes: `time` is in
/// milliseconds, without pauses.
export function createTransfers({ now = () => performance.now(), onDone } = {}) {
  let state = { card: null, history: [] };
  const listeners = new Set();
  const set = (change) => {
    state = { ...state, ...change };
    for (const listener of listeners) listener();
  };
  // The transfer on the card. Another one can start while it runs.
  let current = null;

  /// Show a transfer of `size` bytes in `count` chunks. `step(done)` reports chunks
  /// finished, waits while the transfer is paused, and throws an `AbortError` once it
  /// is cancelled; `end(error)` finishes it, successfully when `error` is missing.
  /// A transfer the card no longer shows carries on, unpaused, since its buttons are gone.
  function start({ name, size, count, direction }) {
    let resume = null;
    let paused = null;
    let cancelled = false;
    let active = 0;
    let since = now();
    const me = {};
    const show = (change) => {
      if (current === me) set({ card: { ...state.card, ...change } });
    };
    const progress = (done) => {
      const moved = Math.min(size, Math.round((size * done) / count));
      const seconds = (active + (paused ? 0 : now() - since)) / 1000;
      const speed = done > 0 && seconds > 0 ? moved / seconds : 0;
      show({
        percent: Math.round((done / count) * 100),
        detail: [
          `${formatBytes(moved)} of ${formatBytes(size)}`,
          ...(speed > 0 && done < count ? [`${formatBytes(Math.round(speed))}/s`, timeLeft((size - moved) / speed)] : []),
        ].join(" · "),
      });
    };
    me.setPaused = (on) => {
      if (on && !paused) {
        active += now() - since;
        paused = new Promise((resolve) => { resume = resolve; });
      } else if (!on && paused) {
        since = now();
        paused = null;
        resume();
      }
      show({ paused: Boolean(paused) });
    };
    me.toggle = () => me.setPaused(!paused);
    me.cancel = () => {
      cancelled = true;
      me.setPaused(false);
    };

    const replaced = current;
    current = me;
    replaced?.setPaused(false);
    set({ card: { name, direction, percent: 0, detail: "", paused: false, result: null } });
    progress(0);

    return {
      async step(done) {
        progress(done);
        while (paused) await paused;
        if (cancelled) throw new DOMException("The transfer was cancelled.", "AbortError");
      },
      end(error) {
        const result = !error ? "done" : error.name === "AbortError" ? "cancelled" : "failed";
        me.setPaused(false);
        if (result === "done") {
          progress(count);
          onDone?.({ direction, size, time: active + now() - since });
        }
        else show({ detail: result === "cancelled" ? "Cancelled" : "Failed" });
        show({ result });
        set({ history: [{ id: crypto.randomUUID(), name, size, direction, result, at: new Date() }, ...state.history] });
      },
    };
  }

  return {
    start,
    togglePause: () => current?.toggle(),
    cancel: () => current?.cancel(),
    /// Forget what was moved.
    clear: () => set({ card: null, history: [] }),
    getState: () => state,
    subscribe: (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
}
