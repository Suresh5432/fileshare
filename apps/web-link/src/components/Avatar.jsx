import { AVATARS } from "../lib/avatars.js";

const INK = "#2a2438";
const Eyes = ({ y = 29, apart = 5, size = 1.6 }) => (
  <g fill={INK}><circle cx={32 - apart} cy={y} r={size} /><circle cx={32 + apart} cy={y} r={size} /></g>
);
const Stroke = ({ d, color = INK, width = 1.6 }) => <path d={d} fill="none" stroke={color} strokeWidth={width} strokeLinecap="round" strokeLinejoin="round" />;

/// Hair behind the head, then in front of it.
const HAIR = {
  short: [null, <path key="f" d="M19 28c-2-13 5-18 13-18s15 5 13 18c-1-5-3-8-6-9-5 2-11 2-15 0-3 1-4 4-5 9z" />],
  side: [null, <path key="f" d="M19 28c-2-13 5-18 14-18 8 0 14 5 12 18-1-4-2-7-4-9-7 1-13-1-17-4-1 5-4 7-5 13z" />],
  spiky: [null, <path key="f" d="M19 27l-3-7 5 1-2-8 7 4 1-8 6 6 5-7 2 8 7-3-2 8 4 1-4 5c-1-4-2-6-4-7-6 1-13 1-18 0-2 1-3 4-4 7z" />],
  long: [<path key="b" d="M16 30c-1-14 7-20 16-20s17 6 16 20c0 7 1 14 3 20H13c2-6 3-13 3-20z" />,
    <path key="f" d="M19 29c-1-12 5-18 13-18s14 6 13 18c-1-5-4-8-9-10-5 0-8-1-10-3-1 5-6 7-7 13z" />],
  bob: [<path key="b" d="M16 28c0-12 7-18 16-18s16 6 16 18v9c0 4-3 5-6 5H22c-3 0-6-1-6-5z" />,
    <path key="f" d="M19 28c-1-12 5-17 13-17s14 5 13 17c-1-3-1-5-3-7H22c-2 2-2 4-3 7z" />],
  bun: [<circle key="b" cx="32" cy="8.5" r="6" />,
    <path key="f" d="M19 28c-2-12 5-17 13-17s15 5 13 17c-1-5-4-8-13-9-9 1-12 4-13 9z" />],
  curly: [<g key="b"><circle cx="19" cy="24" r="6" /><circle cx="45" cy="24" r="6" /><circle cx="18" cy="32" r="4.5" /><circle cx="46" cy="32" r="4.5" /></g>,
    <g key="f"><circle cx="22" cy="17" r="6" /><circle cx="29" cy="13" r="6.5" /><circle cx="37" cy="13" r="6.5" /><circle cx="43" cy="18" r="6" /></g>],
  hijab: [<path key="b" d="M15 30c0-14 7-21 17-21s17 7 17 21c0 9 1 14 4 20H11c3-6 4-11 4-20z" />,
    <path key="f" fillRule="evenodd" d="M32 11c-9 0-15 6-15 18 0 10 6 17 15 17s15-7 15-17c0-12-6-18-15-18zm0 7c7 0 10 4 10 11s-4 12-10 12-10-5-10-12 3-11 10-11z" />],
  turban: [null, <g key="f"><path d="M17 25c-2-11 5-18 15-18s17 7 15 18c-4-4-9-6-15-6s-11 2-15 6z" /><path d="M20 20c6-3 15-6 22-10M26 9c4 2 13 7 18 12" fill="none" stroke="#fff" strokeOpacity="0.45" strokeWidth="1.4" /></g>],
  cap: [null, <g key="f"><path d="M18 23c-1-9 6-14 14-14s15 5 14 14z" /><path d="M31 21h19c2 0 3 4 0 4H18v-2z" /></g>],
  bald: [null, null],
};

const EXTRAS = {
  glasses: () => <g fill="#fff" fillOpacity="0.35" stroke={INK} strokeWidth="1.3"><circle cx="26.5" cy="29" r="4.2" /><circle cx="37.5" cy="29" r="4.2" /><path d="M30.7 29h2.6" /></g>,
  beard: ({ hair, style }) => <path fill={style === "turban" ? "#2a1d19" : hair} d="M20 30c0 10 5 14.5 12 14.500S44 40 44 30c-2 4-4 4-6 3-4-1.5-8-1.5-12 0-2 1-4 1-6-3zm8 6.500q4 2.5 8 0-1 3.5-4 3.500t-4-3.500z" fillRule="evenodd" />,
  moustache: ({ hair }) => <path fill={hair} d="M32 33c-2-1.5-6-1-8 2 3 1.5 6 1 8-.5 2 1.5 5 2 8 .5-2-3-6-3.5-8-2z" />,
  freckles: () => <g fill="#c9764f" fillOpacity="0.7"><circle cx="24" cy="33" r=".7" /><circle cx="26" cy="34.2" r=".7" /><circle cx="38" cy="34.2" r=".7" /><circle cx="40" cy="33" r=".7" /></g>,
  earrings: () => <g fill="#ffc83d"><circle cx="19.5" cy="34" r="1.7" /><circle cx="44.5" cy="34" r="1.7" /></g>,
  headphones: () => <g><Stroke d="M18 28c-1-14 6-20 14-20s15 6 14 20" color="#26305e" width={3} /><g fill="#40d9ff"><rect x="14.5" y="25" width="6" height="10" rx="3" /><rect x="43.5" y="25" width="6" height="10" rx="3" /></g></g>,
};

function Person(one) {
  const { skin, hair, style, shirt, extras } = one;
  const [behind, before] = HAIR[style];
  return (
    <>
      <g fill={hair}>{behind}</g>
      <path fill={shirt} d="M9 64c0-11 9-17 23-17s23 6 23 17z" />
      <path fill={skin} d="M27 38h10v9c0 3-2 5-5 5s-5-2-5-5z" />
      <path fill="#000" fillOpacity="0.1" d="M27 41c3 3 7 3 10 0v3c-3 2-7 2-10 0z" />
      {style !== "hijab" && <g fill={skin}><circle cx="20" cy="30" r="3" /><circle cx="44" cy="30" r="3" /></g>}
      <path fill={skin} d="M20 27c0-9 5-13 12-13s12 4 12 13c0 9-5 16-12 16s-12-7-12-16z" />
      <g fill="#ff6b6b" fillOpacity="0.22"><circle cx="24.5" cy="34" r="2.6" /><circle cx="39.5" cy="34" r="2.6" /></g>
      <Eyes />
      <Stroke d="M24.5 25.200q2-1.4 4 0M35.5 25.200q2-1.4 4 0" color={INK} width={1.2} />
      {extras.map((name) => name === "beard" && <g key={name}>{EXTRAS.beard(one)}</g>)}
      <Stroke d="M28 36.300q4 3 8 0" color="#a33b4a" width={1.7} />
      <g fill={hair}>{before}</g>
      {extras.map((name) => name !== "beard" && <g key={name}>{EXTRAS[name](one)}</g>)}
    </>
  );
}

const EARS = {
  pointed: ({ fur, light }) => <><path fill={fur} d="M13 32 15 9l16 10zM51 32 49 9 33 19z" /><path fill={light} d="M17 24l1-9 7 5zM47 24l-1-9-7 5z" /></>,
  round: ({ fur, light }) => <><g fill={fur}><circle cx="17" cy="19" r="7" /><circle cx="47" cy="19" r="7" /></g><g fill={light}><circle cx="17" cy="19" r="3.5" /><circle cx="47" cy="19" r="3.5" /></g></>,
  darkRound: () => <g fill={INK}><circle cx="17" cy="18" r="7" /><circle cx="47" cy="18" r="7" /></g>,
  bigRound: ({ fur, light }) => <><g fill={fur}><circle cx="14" cy="22" r="10" /><circle cx="50" cy="22" r="10" /></g><g fill={light}><circle cx="14" cy="22" r="5.5" /><circle cx="50" cy="22" r="5.5" /></g></>,
  floppy: () => <path fill="#8a5a34" d="M18 17c-9 1-12 10-9 22 1 4 7 3 8-1zM46 17c9 1 12 10 9 22-1 4-7 3-8-1z" />,
  long: ({ fur }) => <><g fill={fur}><ellipse cx="24" cy="14" rx="5.5" ry="14" /><ellipse cx="40" cy="14" rx="5.5" ry="14" /></g><g fill="#f7b6c6"><ellipse cx="24" cy="14" rx="2.5" ry="10" /><ellipse cx="40" cy="14" rx="2.5" ry="10" /></g></>,
  side: ({ fur, light }) => <><g fill={fur}><circle cx="12" cy="33" r="7" /><circle cx="52" cy="33" r="7" /></g><g fill={light}><circle cx="12" cy="33" r="3.8" /><circle cx="52" cy="33" r="3.8" /></g></>,
  tufts: ({ fur }) => <path fill={fur} d="M14 30 13 11l14 8zM50 30l1-19-14 8z" />,
  none: () => null,
};

const Nose = ({ y = 38, size = 1 }) => <ellipse cx="32" cy={y} rx={3 * size} ry={2.2 * size} fill={INK} />;

function Animal({ fur, light, ears, extras }) {
  const has = (name) => extras.includes(name);
  const plain = !["snout", "frog", "beak", "bigNose"].some(has);
  return (
    <>
      {has("mane") && <circle cx="32" cy="35" r="26" fill="#b8622a" />}
      {EARS[ears]({ fur, light })}
      {has("frog") && <><g fill={fur}><circle cx="20" cy="19" r="8" /><circle cx="44" cy="19" r="8" /></g><g fill="#fff"><circle cx="20" cy="19" r="5" /><circle cx="44" cy="19" r="5" /></g></>}
      <ellipse cx="32" cy="36" rx="20" ry="18.5" fill={fur} />
      {has("cheeks") && <path fill={light} d="M12.5 38c6-1 13 1 19.5 8 6.5-7 13.5-9 19.5-8-1 10-9 16.5-19.5 16.500S13.5 48 12.5 38z" />}
      {has("face") && <path fill={light} d="M32 25c3-4 14-3 14 6 0 4-1 5-1 9 0 8-6 13-13 13s-13-5-13-13c0-4-1-5-1-9 0-9 11-10 14-6z" />}
      {has("beak") && <path fill={light} d="M32 28c4-6 15-4 15 5 0 12-7 20-15 20s-15-8-15-20c0-9 11-11 15-5z" />}
      {has("stripes") && <Stroke d="M32 19v6M27 19.500l1 4.500M37 19.500l-1 4.500M13.5 34h4.500M14 39h4M50.5 34H46M50 39h-4" color="#7a3a12" width={2} />}
      {has("patches") && <g fill={INK}><ellipse cx="24" cy="33" rx="5.5" ry="6.5" transform="rotate(25 24 33)" /><ellipse cx="40" cy="33" rx="5.5" ry="6.5" transform="rotate(-25 40 33)" /></g>}
      {has("rings") && <g fill="#fff"><circle cx="24.5" cy="32" r="6.5" /><circle cx="39.5" cy="32" r="6.5" /></g>}
      {plain && !has("cheeks") && !has("face") && <ellipse cx="32" cy="43" rx="9" ry="7" fill={light} />}
      {has("horn") && <><path fill="#ffc83d" d="M32 1l4.5 19h-9z" /><Stroke d="M29.8 11.500l4 1.500M28.8 16l6.2 2" color="#d9901c" width={1.2} /><path fill="#f277a6" d="M36 18c9-3 15 3 16 11 1 7 5 8 3 14-5-2-7-7-8-12-2-6-5-10-11-13z" /></>}
      {has("frog") ? <Eyes y={19} apart={12} size={2.4} />
        : has("patches") ? <g fill="#fff"><circle cx="25" cy="32.5" r="2" /><circle cx="39" cy="32.5" r="2" /></g>
          : <Eyes y={32} apart={7.5} size={has("rings") ? 3 : 2.3} />}
      {has("snout") && <><ellipse cx="32" cy="41" rx="8" ry="5.5" fill={light} /><g fill="#a84459"><ellipse cx="29" cy="41" rx="1.4" ry="2" /><ellipse cx="35" cy="41" rx="1.4" ry="2" /></g></>}
      {has("bigNose") && <ellipse cx="32" cy="39" rx="4.5" ry="6.5" fill={INK} />}
      {has("beak") && <path fill="#ffae2b" d="M27.5 38.500c2-2.5 7-2.5 9 0L32 45z" />}
      {plain && <Nose y={has("cheeks") ? 44 : 39.5} />}
      {has("tongue") && <path fill="#ff7a90" d="M29.5 45h5v4.500a2.5 2.5 0 0 1-5 0z" />}
      {has("teeth") && <path fill="#fff" stroke="#c9c2d8" strokeWidth=".6" d="M29.5 45h5v5h-5zM32 45v5" />}
      {has("frog") ? <Stroke d="M20 40q12 9 24 0" color="#2c6e2a" width={2} />
        : has("snout") || has("bigNose") ? <Stroke d="M28 48.500q4 3 8 0" />
          : plain && <Stroke d={has("cheeks") ? "M32 46v1.500m-4 0q2 2.5 4 0q2 2.5 4 0" : "M32 41.500V44m-4.5 0q2.2 3 4.5 0q2.3 3 4.5 0"} />}
      {has("whiskers") && <Stroke d="M20 41l-10-2M20 44l-10 2M44 41l10-2M44 44l10 2" color="#6d6780" width={1.1} />}
    </>
  );
}

/// An account's picture, or the first letter of its name while it has none. `label` is
/// for where the picture alone says something.
export function Avatar({ number, name, label, className = "" }) {
  const one = AVATARS[number];
  return (
    <span className={`avatar ${className}`} role={label && "img"} aria-label={label} aria-hidden={label ? undefined : true}>
      {one ? (
        <svg viewBox="0 0 64 64">
          <rect width="64" height="64" fill={one.back} />
          {one.skin ? <Person {...one} /> : <Animal {...one} />}
        </svg>
      ) : <span className="initial">{[...(name || "?")][0].toUpperCase()}</span>}
    </span>
  );
}

export const ProfileLink = ({ avatar, name }) => (
  <a className="profile-link" id="profile-link" href="/l/dashboard#profile" aria-label="Your profile and settings" title="Your profile and settings">
    <Avatar number={avatar} name={name} />
  </a>
);
