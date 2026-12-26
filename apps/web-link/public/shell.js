// How the web account looks and moves: the menu, dropping a file, the chosen file's
// card, a transfer's progress and the list of recent ones. It holds no keys and talks
// to no server; app.js does the work.
import { reorderable, roll, swipeable } from "./motion.js";
import { formatBytes } from "./sharely-link-core.js";

const $ = (id) => document.getElementById(id);

/// A short label for a file's badge: its extension, or what kind of file it is.
export function badge(name, type = "") {
  const extension = /\.([a-z0-9]{1,4})$/i.exec(name)?.[1];
  if (extension) return extension.toUpperCase();
  return type.startsWith("image/") ? "IMG" : type.startsWith("video/") ? "VID" : "FILE";
}

function showPicked() {
  const file = $("file").files[0];
  $("picked").hidden = !file;
  if (!file) return;
  $("picked-badge").textContent = badge(file.name, file.type);
  $("picked-name").textContent = file.name;
  $("picked-size").textContent = formatBytes(file.size);
}

function setUpDropzone() {
  const zone = $("dropzone");
  $("file").addEventListener("change", showPicked);
  for (const type of ["dragenter", "dragover"]) {
    zone.addEventListener(type, (event) => {
      event.preventDefault();
      zone.classList.add("over");
    });
  }
  zone.addEventListener("dragleave", () => zone.classList.remove("over"));
  zone.addEventListener("drop", (event) => {
    event.preventDefault();
    zone.classList.remove("over");
    const [file] = event.dataTransfer?.files ?? [];
    if (!file) return;
    // One file at a time, as the rest of the page expects.
    const one = new DataTransfer();
    one.items.add(file);
    $("file").files = one.files;
    showPicked();
  });
}

/// Time left, in words short enough to sit beside a speed.
export function timeLeft(seconds) {
  if (!Number.isFinite(seconds)) return "";
  if (seconds < 60) return `${Math.max(1, Math.ceil(seconds))} s left`;
  return `${Math.ceil(seconds / 60)} min left`;
}

const transfers = [];
let filter = "all";
// The transfer the card shows. Another one can start while it runs.
let current = null;

function showHistory() {
  const rows = transfers.filter(({ direction }) => filter === "all" || direction === filter);
  $("history-list").replaceChildren(...rows.map(({ name, size, direction, result, at }) => {
    const li = document.createElement("li");
    const text = document.createElement("div");
    const title = document.createElement("strong");
    title.textContent = name;
    const detail = document.createElement("span");
    detail.textContent = `${direction === "sent" ? "Sent" : "Received"} · ${formatBytes(size)} · ${at.toLocaleTimeString()}`;
    text.append(title, detail);
    const state = document.createElement("span");
    state.className = `pill ${result}`;
    state.textContent = { done: "Complete", failed: "Failed", cancelled: "Cancelled" }[result];
    li.append(text, state);
    return li;
  }));
  $("history-empty").hidden = rows.length > 0;
}

function setUpHistory() {
  const buttons = [...document.querySelectorAll("[data-history]")];
  for (const button of buttons) {
    button.addEventListener("click", () => {
      filter = button.dataset.history;
      for (const one of buttons) one.setAttribute("aria-pressed", String(one === button));
      showHistory();
    });
  }
}

/// Show a transfer of `size` bytes in `count` chunks. `step(done)` reports chunks
/// finished, waits while the transfer is paused, and throws an `AbortError` once it
/// is cancelled; `end(error)` finishes it, successfully when `error` is missing.
/// The card shows the latest transfer; one it replaces carries on, unpaused, since its
/// buttons are gone.
export function startTransfer({ name, size, count, direction }) {
  let resume = null;
  let paused = null;
  let cancelled = false;
  let active = 0;
  let since = performance.now();
  const me = {};
  const pause = $("transfer-pause");
  const setPaused = (on) => {
    if (on && !paused) {
      active += performance.now() - since;
      paused = new Promise((resolve) => { resume = resolve; });
    } else if (!on && paused) {
      since = performance.now();
      paused = null;
      resume();
    }
    if (current !== me) return;
    pause.textContent = paused ? "Resume" : "Pause";
    $("transfer").classList.toggle("paused", Boolean(paused));
  };
  me.release = () => setPaused(false);
  const show = (done) => {
    if (current !== me) return;
    const percent = Math.round((done / count) * 100);
    const moved = Math.min(size, Math.round((size * done) / count));
    const seconds = (active + (paused ? 0 : performance.now() - since)) / 1000;
    const speed = done > 0 && seconds > 0 ? moved / seconds : 0;
    $("transfer-bar").style.width = `${percent}%`;
    $("transfer-progress").setAttribute("aria-valuenow", String(percent));
    roll($("transfer-percent"), `${percent}%`);
    $("transfer-detail").textContent = [
      `${formatBytes(moved)} of ${formatBytes(size)}`,
      ...(speed > 0 && done < count ? [`${formatBytes(Math.round(speed))}/s`, timeLeft((size - moved) / speed)] : []),
    ].join(" · ");
  };

  const replaced = current;
  current = me;
  replaced?.release();
  $("transfer").classList.remove("done", "failed");
  $("transfer-badge").textContent = badge(name);
  $("transfer-name").textContent = name;
  $("transfer-buttons").hidden = false;
  setPaused(false);
  pause.onclick = () => setPaused(!paused);
  $("transfer-cancel").onclick = () => {
    cancelled = true;
    setPaused(false);
  };
  show(0);
  $("transfer").hidden = false;

  return {
    async step(done) {
      show(done);
      while (paused) await paused;
      if (cancelled) throw new DOMException("The transfer was cancelled.", "AbortError");
    },
    end(error) {
      const result = !error ? "done" : error.name === "AbortError" ? "cancelled" : "failed";
      setPaused(false);
      if (current === me) {
        $("transfer-buttons").hidden = true;
        $("transfer").classList.toggle("done", result === "done");
        $("transfer").classList.toggle("failed", result !== "done");
        if (result === "done") show(count);
        else $("transfer-detail").textContent = result === "cancelled" ? "Cancelled" : "Failed";
      }
      transfers.unshift({ name, size, direction, result, at: new Date() });
      showHistory();
    },
  };
}

/// Mark the menu entry of the section in view.
function setUpTabs() {
  const tabs = [...document.querySelectorAll(".tabs a")];
  const mark = (id) => {
    for (const tab of tabs) {
      if (tab.hash === `#${id}`) tab.setAttribute("aria-current", "true");
      else tab.removeAttribute("aria-current");
    }
  };
  for (const tab of tabs) tab.addEventListener("click", () => mark(tab.hash.slice(1)));
  if (typeof IntersectionObserver !== "function") return;
  const seen = new IntersectionObserver((entries) => {
    const first = entries.find((entry) => entry.isIntersecting);
    if (first) mark(first.target.id);
  }, { rootMargin: "-20% 0px -65% 0px" });
  for (const tab of tabs) seen.observe(document.querySelector(tab.hash));
}

/// Show what `#status` says as a pile of messages: the newest in front, all of them
/// spread out while the pointer or focus is on the pile. `#status` itself keeps the
/// latest text and is what screen readers announce.
function setUpMessages() {
  const status = $("status");
  const pile = $("toasts");
  const arrange = () => {
    let above = 0;
    [...pile.children].filter((one) => !one.classList.contains("leaving")).forEach((toast, index) => {
      toast.style.setProperty("--index", String(index));
      toast.style.setProperty("--above", `${above}px`);
      above += toast.offsetHeight + 10;
    });
    pile.style.setProperty("--spread", `${above}px`);
  };
  const dismiss = (toast) => {
    if (toast.classList.contains("leaving")) return;
    toast.classList.add("leaving");
    arrange();
    setTimeout(() => toast.remove(), 260);
  };
  const expire = (toast) => {
    clearTimeout(toast.timer);
    // An error stays until it is dismissed.
    if (toast.classList.contains("error")) return;
    toast.timer = setTimeout(() => {
      if (pile.matches(":hover, :focus-within")) expire(toast);
      else dismiss(toast);
    }, 8000);
  };
  new MutationObserver(() => {
    const message = status.textContent;
    const front = pile.querySelector(".toast:not(.leaving)");
    // Progress ("… 2 of 7") gives way to whatever is said next.
    const replaces = front?.dataset.progress === "yes";
    if (!message) {
      if (replaces) dismiss(front);
      return;
    }
    let toast = front;
    if (!replaces) {
      toast = document.createElement("div");
      const words = document.createElement("p");
      const close = document.createElement("button");
      close.type = "button";
      close.textContent = "×";
      close.setAttribute("aria-label", "Dismiss");
      close.addEventListener("click", () => dismiss(toast));
      toast.append(words, close);
      pile.prepend(toast);
      for (const old of [...pile.children].slice(5)) old.remove();
    }
    toast.className = "toast";
    toast.classList.toggle("error", status.classList.contains("error"));
    toast.dataset.progress = /\d+ of \d+$/.test(message) ? "yes" : "no";
    toast.querySelector("p").textContent = message;
    expire(toast);
    arrange();
  }).observe(status, { childList: true, characterData: true, subtree: true });
}

/// Faces for the people and devices a file can go to, standing for the choices in
/// `#send-to`: a stack that spreads apart, where picking one picks that choice.
export function showPeople() {
  const select = $("send-to");
  const faces = [...select.options].slice(0, 6).map((option, index) => {
    const face = document.createElement("button");
    face.type = "button";
    face.className = `face tone-${index % 5}`;
    face.textContent = [...option.label][0]?.toUpperCase() ?? "?";
    face.title = option.label;
    face.setAttribute("aria-label", `Send to ${option.label}`);
    face.addEventListener("click", () => {
      select.selectedIndex = index;
      mark();
    });
    return face;
  });
  const mark = () => faces.forEach((face, index) =>
    face.setAttribute("aria-pressed", String(index === select.selectedIndex)));
  select.onchange = mark;
  $("people-stack").replaceChildren(...faces);
  mark();
}

/// Once the account is shown, swap the welcome for it and go to the section the
/// address names, which was hidden when the page loaded.
function followSignIn() {
  const update = () => {
    const open = !$("dashboard").hidden;
    const opened = open && !document.body.classList.contains("signed-in");
    document.body.classList.toggle("signed-in", open);
    if (!open) {
      // Forgetting the device forgets what it moved, too.
      transfers.length = 0;
      showHistory();
      $("transfer").hidden = true;
    }
    if (opened && /^#[a-z-]+$/.test(location.hash)) {
      document.querySelector(location.hash)?.scrollIntoView();
    }
  };
  new MutationObserver(update).observe($("dashboard"), { attributes: true, attributeFilter: ["hidden"] });
  update();
}

if (typeof document !== "undefined" && document.getElementById("dashboard")) {
  setUpDropzone();
  setUpTabs();
  setUpHistory();
  setUpMessages();
  for (const id of ["inbox", "links", "devices", "contacts"]) swipeable($(id));
  reorderable($("contacts"));
  followSignIn();
}
