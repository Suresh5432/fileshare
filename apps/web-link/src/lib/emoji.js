// The emoji in the chat's picker, and the ones used last. No DOM here.

/// `[name, the emoji]`, a space between each.
export const EMOJI = [
  ["Smileys", "😀 😃 😄 😁 😆 😅 🤣 😂 🙂 😉 😊 😇 🥰 😍 🤩 😘 😋 😛 😜 🤪 🤑 🤗 🤭 🤫 🤔 🤨 😐 😑 😏 😒 🙄 😬 😌 😔 😴 🤤 😷 🤒 🤧 🥵 🥶 🥴 😵 🤯 🤠 🥳 😎 🤓 😕 😟 🙁 😮 😲 😳 🥺 😨 😰 😢 😭 😱 😩 🥱 😤 😡 🤬 😈 💀 💩 🤡 👻 👽 🤖"],
  ["People", "👋 🤚 ✋ 🖖 👌 🤏 ✌️ 🤞 🤟 🤘 🤙 👈 👉 👆 👇 ☝️ 👍 👎 ✊ 👊 👏 🙌 👐 🤝 🙏 ✍️ 💪 👀 🧠 👶 🧑 👩 👨 🧓 🤷 🤦 🙋 🙇 💃 🕺 🏃 👪"],
  ["Hearts", "❤️ 🧡 💛 💚 💙 💜 🖤 🤍 🤎 💔 💕 💞 💓 💗 💖 💘 💝 💯 💥 💫 ✨ ⭐ 🔥 🎉 🎊"],
  ["Nature", "🐶 🐱 🐭 🐰 🦊 🐻 🐼 🐨 🐯 🦁 🐮 🐷 🐸 🐵 🙈 🙉 🙊 🐔 🐧 🦉 🦄 🐝 🦋 🐢 🐙 🐬 🐳 🐘 🌸 🌹 🌻 🌲 🌴 🍀 🍁 🌍 🌙 ☀️ ⛅ 🌧️ ⚡ ❄️ 🌈 🌊"],
  ["Food", "🍎 🍌 🍉 🍇 🍓 🍍 🥭 🥑 🍅 🌽 🌶️ 🍞 🧀 🥚 🍳 🥞 🍔 🍟 🍕 🌭 🥪 🌮 🍜 🍝 🍛 🍚 🍣 🍦 🍩 🍪 🎂 🍫 🍿 ☕ 🍵 🧃 🍺 🍷 🥂"],
  ["Things", "⚽ 🏀 🏏 🎾 🏆 🎮 🎲 🎨 🎬 🎤 🎧 🎸 🚗 🚕 🚌 🚲 🚂 ✈️ 🚀 🏠 🏖️ ⏰ 📱 💻 📷 💡 📚 📎 📌 📁 📄 📦 ✉️ 🔒 🔑 🎁 🎈 💰 🛒 ✅ ❌ ❓ ❗ ➡️ ⬅️"],
].map(([name, all]) => [name, all.split(" ")]);

const USED = "sharely-emoji";
const MOST = 16;

export function usedEmoji() {
  try {
    const all = new Set(EMOJI.flatMap(([, some]) => some));
    return JSON.parse(localStorage.getItem(USED)).filter((one) => all.has(one)).slice(0, MOST);
  } catch {
    return [];
  }
}
export function rememberEmoji(emoji) {
  try {
    localStorage.setItem(USED, JSON.stringify([emoji, ...usedEmoji().filter((one) => one !== emoji)].slice(0, MOST)));
  } catch { /* Not remembered. */ }
}

const ONE = String.raw`(?:\p{Regional_Indicator}{2}|\p{Extended_Pictographic}(?:\uFE0F|\p{Emoji_Modifier})?(?:\u200D\p{Extended_Pictographic}(?:\uFE0F|\p{Emoji_Modifier})?)*)`;
const FEW = new RegExp(`^${ONE}(?:\\s*${ONE}){0,2}$`, "u");
/// Up to three emoji and nothing else: they are shown large.
export const onlyEmoji = (text) => FEW.test(text);
