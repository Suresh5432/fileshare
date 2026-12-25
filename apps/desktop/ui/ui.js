// The pieces every screen is made of. Text always goes in as text, never as HTML.
import { call, reveal } from "./bridge.js";

const $ = (id) => document.getElementById(id);

/// An element. Properties are set as properties, `on…` ones as listeners; children
/// that are null or false are left out.
export function h(tag, props, ...children) {
  const element = document.createElement(tag);
  for (const [name, value] of Object.entries(props ?? {})) {
    if (name.startsWith("on")) element.addEventListener(name.slice(2), value);
    else if (name.startsWith("aria-")) element.setAttribute(name, value);
    else element[name] = value;
  }
  element.append(...children.flat().filter((child) => child != null && child !== false));
  return element;
}

export const card = (title, ...children) =>
  h("section", { className: "card" }, title && h("h2", {}, title), ...children);
export const note = (text) => h("p", { className: "muted small" }, text);
export const row = (...children) => h("div", { className: "row" }, ...children);
export const field = (label, control) => h("label", {}, label, control);
export const check = (label, control) => h("label", { className: "check" }, control, label);
export const item = (title, detail, ...buttons) =>
  h("div", { className: "item" }, h("div", {}, h("p", {}, title), detail && note(detail)), ...buttons);

export function say(text, isError = false) {
  $("message").textContent = text ?? "";
  $("message").classList.toggle("error", isError);
}

/// Cancelling is not a failure.
export const fail = (error) => say(error.message ?? String(error), error.kind !== "cancelled");

/// The screen shown now, and drawing it. `leave` ends its background work.
let current;
let leave = () => {};

export async function show(screen) {
  leave();
  const visit = new AbortController();
  leave = () => visit.abort();
  current = screen;
  for (const button of $("nav").children) {
    if (button.dataset.screen === screen.name) button.setAttribute("aria-current", "page");
    else button.removeAttribute("aria-current");
  }
  let content;
  try {
    content = await screen(visit.signal);
  } catch (error) {
    content = [h("p", { className: "error" }, error.message ?? String(error)),
      h("button", { onclick: () => show(screen) }, "Try again")];
  }
  if (visit.signal.aborted) return;
  $("main").replaceChildren(h("h1", {}, screen.title), ...content.filter(Boolean));
}

export const refresh = () => show(current);
export const showing = () => current;

/// A button that does something and then redraws its screen, unless the user has gone
/// to another. `action` returns what to say; `undefined` changes nothing.
export function button(label, action, { kind = "", disabled = false } = {}) {
  const element = h("button", { type: "button", className: kind, disabled }, label);
  element.addEventListener("click", async () => {
    const screen = current;
    element.disabled = true;
    try {
      const message = await action();
      if (message === undefined) return;
      if (current === screen) await refresh();
      say(message);
    } catch (error) {
      fail(error);
    } finally {
      element.disabled = false;
    }
  });
  return element;
}

export const plain = (label, action) => button(label, action, { kind: "plain" });
export const danger = (label, action) => button(label, action, { kind: "danger" });

// Not a submit button: the first of those is what Enter presses.
$("ask-no").addEventListener("click", () => $("ask").close("cancel"));

/// Ask before something that cannot be undone. With `value`, asks for text: the
/// answer is what was typed, or null.
export async function ask(title, text, yes, value) {
  const input = $("ask-input");
  $("ask-title").textContent = title;
  $("ask-text").textContent = text;
  $("ask-yes").textContent = yes;
  $("ask-yes").className = value === undefined ? "danger" : "";
  input.hidden = value === undefined;
  input.required = value !== undefined;
  input.value = value ?? "";
  const dialog = $("ask");
  dialog.returnValue = "";
  dialog.showModal();
  await new Promise((resolve) => dialog.addEventListener("close", resolve, { once: true }));
  const agreed = dialog.returnValue === "yes";
  return value === undefined ? agreed : agreed ? input.value : null;
}

/// Run a transfer with a line at the foot of the window, whatever screen is shown.
/// Receives have a key (`transfer`): they report how far they are and can be stopped.
export async function transfer(title, command, args, { cancellable = false } = {}) {
  const key = cancellable ? crypto.randomUUID() : undefined;
  const text = h("p", {}, title);
  const bar = h("progress", { "aria-label": title });
  const line = h("div", { className: "item" }, h("div", {}, text, bar),
    cancellable && plain("Cancel", async () => { await call("cancel_transfer", { transfer: key }); }));
  $("transfers").append(line);
  const timer = cancellable && setInterval(async () => {
    const progress = await call("transfer", { transfer: key }).catch(() => null);
    if (!progress) return;
    bar.value = progress.fraction;
    text.textContent = `${title} ${size(progress.done)} of ${size(progress.total)}`;
  }, 400);
  try {
    return await call(command, cancellable ? { ...args, transfer: key } : args);
  } finally {
    clearInterval(timer);
    line.remove();
  }
}

export const revealButton = (path) => plain("Show in folder", async () => { await reveal(path); });

export function size(bytes) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let unit = 0;
  while (bytes >= 1000 && unit < units.length - 1) {
    bytes /= 1000;
    unit += 1;
  }
  return `${unit ? bytes.toFixed(bytes < 10 ? 1 : 0) : bytes} ${units[unit]}`;
}

export const date = (seconds) =>
  new Date(seconds * 1000).toLocaleString([], { dateStyle: "medium", timeStyle: "short" });

export async function qr(text) {
  const { size: side, modules } = await call("qr", { text });
  const canvas = h("canvas", { className: "qr", width: side, height: side });
  canvas.style.imageRendering = "pixelated";
  const context = canvas.getContext("2d");
  modules.forEach((dark, at) => dark && context.fillRect(at % side, Math.floor(at / side), 1, 1));
  return canvas;
}

/// Wait, but no longer than the screen is shown.
export const pause = (ms, signal) => new Promise((resolve) => {
  const timer = setTimeout(resolve, ms);
  signal?.addEventListener("abort", () => { clearTimeout(timer); resolve(); }, { once: true });
});
