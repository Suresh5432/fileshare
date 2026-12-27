// Made from the website's pictures (`apps/web-link/src/lib/avatars.js`, `stickers.js` and
// `emoji.js`), in the same order: an account stores a picture's number, a message a sticker's id.

pub(super) const AVATARS: [(&str, &[u8]); 40] = [
    (
        "Person with short dark hair",
        include_bytes!("../pictures/avatar-0.webp"),
    ),
    (
        "Person with long brown hair",
        include_bytes!("../pictures/avatar-1.webp"),
    ),
    (
        "Person with a beard",
        include_bytes!("../pictures/avatar-2.webp"),
    ),
    (
        "Person with black curls",
        include_bytes!("../pictures/avatar-3.webp"),
    ),
    (
        "Person with glasses",
        include_bytes!("../pictures/avatar-4.webp"),
    ),
    (
        "Person with a red bun",
        include_bytes!("../pictures/avatar-5.webp"),
    ),
    (
        "Person in a hijab",
        include_bytes!("../pictures/avatar-6.webp"),
    ),
    (
        "Person in a turban",
        include_bytes!("../pictures/avatar-7.webp"),
    ),
    (
        "Person with a blond bob",
        include_bytes!("../pictures/avatar-8.webp"),
    ),
    (
        "Person with spiky hair",
        include_bytes!("../pictures/avatar-9.webp"),
    ),
    (
        "Person with grey hair",
        include_bytes!("../pictures/avatar-10.webp"),
    ),
    (
        "Person in a blue cap",
        include_bytes!("../pictures/avatar-11.webp"),
    ),
    (
        "Person with headphones",
        include_bytes!("../pictures/avatar-12.webp"),
    ),
    (
        "Person with a pink bob",
        include_bytes!("../pictures/avatar-13.webp"),
    ),
    (
        "Bald person with a beard",
        include_bytes!("../pictures/avatar-14.webp"),
    ),
    (
        "Person with a black bun",
        include_bytes!("../pictures/avatar-15.webp"),
    ),
    (
        "Person with long black hair",
        include_bytes!("../pictures/avatar-16.webp"),
    ),
    (
        "Person with brown curls",
        include_bytes!("../pictures/avatar-17.webp"),
    ),
    (
        "Person in a red cap",
        include_bytes!("../pictures/avatar-18.webp"),
    ),
    (
        "Person with long silver hair",
        include_bytes!("../pictures/avatar-19.webp"),
    ),
    (
        "Person with a moustache",
        include_bytes!("../pictures/avatar-20.webp"),
    ),
    (
        "Person with blue spiky hair",
        include_bytes!("../pictures/avatar-21.webp"),
    ),
    (
        "Person in a green hijab",
        include_bytes!("../pictures/avatar-22.webp"),
    ),
    (
        "Person with red curls",
        include_bytes!("../pictures/avatar-23.webp"),
    ),
    ("Cat", include_bytes!("../pictures/avatar-24.webp")),
    ("Dog", include_bytes!("../pictures/avatar-25.webp")),
    ("Fox", include_bytes!("../pictures/avatar-26.webp")),
    ("Panda", include_bytes!("../pictures/avatar-27.webp")),
    ("Bear", include_bytes!("../pictures/avatar-28.webp")),
    ("Rabbit", include_bytes!("../pictures/avatar-29.webp")),
    ("Koala", include_bytes!("../pictures/avatar-30.webp")),
    ("Lion", include_bytes!("../pictures/avatar-31.webp")),
    ("Tiger", include_bytes!("../pictures/avatar-32.webp")),
    ("Pig", include_bytes!("../pictures/avatar-33.webp")),
    ("Frog", include_bytes!("../pictures/avatar-34.webp")),
    ("Monkey", include_bytes!("../pictures/avatar-35.webp")),
    ("Penguin", include_bytes!("../pictures/avatar-36.webp")),
    ("Owl", include_bytes!("../pictures/avatar-37.webp")),
    ("Mouse", include_bytes!("../pictures/avatar-38.webp")),
    ("Unicorn", include_bytes!("../pictures/avatar-39.webp")),
];

/// The id, what it says, what it shows, and the picture.
pub(super) const STICKERS: [(&str, &str, &str, &[u8]); 20] = [
    (
        "hello",
        "Hello!",
        "Pip waves",
        include_bytes!("../pictures/sticker-hello.webp"),
    ),
    (
        "ok",
        "OK!",
        "Pip gives a thumbs up",
        include_bytes!("../pictures/sticker-ok.webp"),
    ),
    (
        "haha",
        "Haha",
        "Pip laughs until the tears come",
        include_bytes!("../pictures/sticker-haha.webp"),
    ),
    (
        "love",
        "Love it",
        "Pip has hearts for eyes",
        include_bytes!("../pictures/sticker-love.webp"),
    ),
    (
        "thanks",
        "Thank you",
        "Pip holds a big heart",
        include_bytes!("../pictures/sticker-thanks.webp"),
    ),
    (
        "yay",
        "Yay!",
        "Pip has a party",
        include_bytes!("../pictures/sticker-yay.webp"),
    ),
    (
        "sent",
        "Sent!",
        "Pip rides a paper plane",
        include_bytes!("../pictures/sticker-sent.webp"),
    ),
    (
        "got-it",
        "Got it!",
        "Pip holds a parcel",
        include_bytes!("../pictures/sticker-got-it.webp"),
    ),
    (
        "secret",
        "Top secret",
        "Pip hides behind a padlock",
        include_bytes!("../pictures/sticker-secret.webp"),
    ),
    (
        "almost",
        "99%…",
        "Pip waits for the last percent",
        include_bytes!("../pictures/sticker-almost.webp"),
    ),
    (
        "too-big",
        "Too big!",
        "Pip is squashed by a folder",
        include_bytes!("../pictures/sticker-too-big.webp"),
    ),
    (
        "final",
        "final_v7_FINAL",
        "Pip is lost in a pile of files",
        include_bytes!("../pictures/sticker-final.webp"),
    ),
    (
        "no-wifi",
        "No Wi-Fi? Ha!",
        "Pip laughs at a missing signal",
        include_bytes!("../pictures/sticker-no-wifi.webp"),
    ),
    (
        "coffee",
        "Coffee first",
        "Pip needs a coffee",
        include_bytes!("../pictures/sticker-coffee.webp"),
    ),
    (
        "cool",
        "Easy.",
        "Pip wears sunglasses",
        include_bytes!("../pictures/sticker-cool.webp"),
    ),
    (
        "oops",
        "Oops",
        "Pip sent it to the wrong chat",
        include_bytes!("../pictures/sticker-oops.webp"),
    ),
    (
        "nooo",
        "Nooo",
        "Pip cries a puddle",
        include_bytes!("../pictures/sticker-nooo.webp"),
    ),
    (
        "grr",
        "Grrr",
        "Pip steams with anger",
        include_bytes!("../pictures/sticker-grr.webp"),
    ),
    (
        "monday",
        "Monday…",
        "Pip melts",
        include_bytes!("../pictures/sticker-monday.webp"),
    ),
    (
        "zzz",
        "Good night",
        "Pip sleeps",
        include_bytes!("../pictures/sticker-zzz.webp"),
    ),
];

pub(super) const EMOJI: [(&str, &str); 6] = [
    (
        "Smileys",
        "😀 😃 😄 😁 😆 😅 🤣 😂 🙂 😉 😊 😇 🥰 😍 🤩 😘 😋 😛 😜 🤪 🤑 🤗 🤭 🤫 🤔 🤨 😐 😑 😏 😒 🙄 😬 😌 😔 😴 🤤 😷 🤒 🤧 🥵 🥶 🥴 😵 🤯 🤠 🥳 😎 🤓 😕 😟 🙁 😮 😲 😳 🥺 😨 😰 😢 😭 😱 😩 🥱 😤 😡 🤬 😈 💀 💩 🤡 👻 👽 🤖",
    ),
    (
        "People",
        "👋 🤚 ✋ 🖖 👌 🤏 ✌️ 🤞 🤟 🤘 🤙 👈 👉 👆 👇 ☝️ 👍 👎 ✊ 👊 👏 🙌 👐 🤝 🙏 ✍️ 💪 👀 🧠 👶 🧑 👩 👨 🧓 🤷 🤦 🙋 🙇 💃 🕺 🏃 👪",
    ),
    (
        "Hearts",
        "❤️ 🧡 💛 💚 💙 💜 🖤 🤍 🤎 💔 💕 💞 💓 💗 💖 💘 💝 💯 💥 💫 ✨ ⭐ 🔥 🎉 🎊",
    ),
    (
        "Nature",
        "🐶 🐱 🐭 🐰 🦊 🐻 🐼 🐨 🐯 🦁 🐮 🐷 🐸 🐵 🙈 🙉 🙊 🐔 🐧 🦉 🦄 🐝 🦋 🐢 🐙 🐬 🐳 🐘 🌸 🌹 🌻 🌲 🌴 🍀 🍁 🌍 🌙 ☀️ ⛅ 🌧️ ⚡ ❄️ 🌈 🌊",
    ),
    (
        "Food",
        "🍎 🍌 🍉 🍇 🍓 🍍 🥭 🥑 🍅 🌽 🌶️ 🍞 🧀 🥚 🍳 🥞 🍔 🍟 🍕 🌭 🥪 🌮 🍜 🍝 🍛 🍚 🍣 🍦 🍩 🍪 🎂 🍫 🍿 ☕ 🍵 🧃 🍺 🍷 🥂",
    ),
    (
        "Things",
        "⚽ 🏀 🏏 🎾 🏆 🎮 🎲 🎨 🎬 🎤 🎧 🎸 🚗 🚕 🚌 🚲 🚂 ✈️ 🚀 🏠 🏖️ ⏰ 📱 💻 📷 💡 📚 📎 📌 📁 📄 📦 ✉️ 🔒 🔑 🎁 🎈 💰 🛒 ✅ ❌ ❓ ❗ ➡️ ⬅️",
    ),
];
