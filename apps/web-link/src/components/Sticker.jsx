import { OwnSticker } from "./OwnSticker.jsx";
import { stickerOf } from "../lib/stickers.js";

// Pip, Sharely's mascot: the rounded square of the logo, come to life.
const BODY = "#5a4cf0";
const DEEP = "#4335c9";
const INK = "#1d1848";
const LIGHT = "#8f9bff";
const line = { fill: "none", strokeLinecap: "round", strokeLinejoin: "round" };
const Line = ({ d, color = INK, width = 3 }) => <path d={d} stroke={color} strokeWidth={width} {...line} />;
const Dot = ({ x, y, r = 3.6, fill = INK }) => <circle cx={x} cy={y} r={r} fill={fill} />;
const heart = (x, y, s) => `M${x} ${y + 3 * s}C${x - 9 * s} ${y - 4 * s} ${x - 4 * s} ${y - 9 * s} ${x} ${y - 4 * s}C${x + 4 * s} ${y - 9 * s} ${x + 9 * s} ${y - 4 * s} ${x} ${y + 3 * s}z`;
const Heart = ({ x, y, s = 1, fill = "#ff4f7b" }) => <path d={heart(x, y, s)} fill={fill} />;

/// Arms are drawn from the shoulders, at about 34 and 86 across and 66 down.
const LEFT = { down: "M34 64q-10 4-10 14", up: "M34 62q-14-4-14-20", front: "M34 66q4 12 14 12", out: "M34 62q-12 0-19-5" };
const RIGHT = { down: "M86 64q10 4 10 14", up: "M86 62q14-4 14-20", front: "M86 66q-4 12-14 12", out: "M86 62q12 0 19-5" };
function Pip({ left = "down", right = "down", arms = true, legs = true, tilt = 0, children }) {
  return (
    <g transform={tilt ? `rotate(${tilt} 60 60)` : undefined}>
      {legs && <Line d="M50 84v9h-5M70 84v9h5" color={DEEP} width={6} />}
      {arms && <><Line d={LEFT[left]} color={DEEP} width={7} /><Line d={RIGHT[right]} color={DEEP} width={7} /></>}
      <rect x="32" y="30" width="56" height="57" rx="19" fill={BODY} />
      <ellipse cx="46" cy="39" rx="9" ry="4.500" fill="#fff" opacity=".45" transform="rotate(-24 46 39)" />
      {children}
    </g>
  );
}
const Cheeks = ({ y = 63 }) => <g fill="#ff7fb0" opacity=".75"><ellipse cx="42" cy={y} rx="4.500" ry="3" /><ellipse cx="78" cy={y} rx="4.500" ry="3" /></g>;
/// Eyes that shine, on the body's own blue.
const Eyes = ({ y = 54, look = 0 }) => (
  <g>{[50, 70].map((x) => <g key={x}><ellipse cx={x} cy={y} rx="6" ry="7" fill="#fff" /><Dot x={x + look} y={y + 1} /><Dot x={x + look + 1.3} y={y - 0.6} r={1.2} fill="#fff" /></g>)}</g>
);
const Happy = ({ y = 55 }) => <Line d={`M44 ${y}q5-8 11 0M65 ${y}q5-8 11 0`} color="#fff" />;
const Grin = ({ y = 64 }) => <><path d={`M50 ${y}h20q-1 13-10 13t-10-13z`} fill={INK} /><path d={`M54 ${y + 9}q6-5 12 0-3 4-6 4t-6-4z`} fill="#ff6f8f" /></>;
const Smile = ({ y = 66 }) => <Line d={`M53 ${y}q7 7 14 0`} color="#fff" />;
const Paper = ({ x, y, turn = 0 }) => (
  <g transform={`translate(${x} ${y}) rotate(${turn})`}><path d="M0 0h16l6 6v22H0z" fill="#fff" stroke="#b9c1f2" strokeWidth="1.500" /><path d="M16 0v6h6" fill="#dfe4ff" stroke="#b9c1f2" strokeWidth="1.500" /><Line d="M5 12h12M5 17h12M5 22h7" color="#b9c1f2" width={2} /></g>
);
const Tear = ({ x, y }) => <path d={`M${x} ${y}q-5 7 0 10 5-3 0-10z`} fill="#6fd0ff" />;

const PICTURES = {
  hello: <><Pip right="up"><Eyes /><Grin /><Cheeks /></Pip><Line d="M108 34l5-5M109 44l7-1M100 28l1-7" color="#ffb52e" /></>,
  ok: <><Pip right="out"><Eyes look={1} /><Smile /><Cheeks /></Pip><g><rect x="98" y="46" width="15" height="17" rx="6" fill="#ffc83d" /><path d="M101 48v-10q0-5 4-5t4 5v10z" fill="#ffc83d" /><Line d="M103 53h9M103 58h9" color="#d9901c" width={1.6} /></g></>,
  haha: <><Pip left="front" right="front" tilt={-8}><Line d="M44 50l10 5-10 4M76 50l-10 5 10 4" color="#fff" /><Grin y={63} /></Pip><Tear x={29} y={50} /><Tear x={92} y={42} /><Line d="M18 34l-6-5M14 44l-8 0M102 30l6-6" color="#ffb52e" /></>,
  love: <><Pip><Heart x={49} y={56} s={1.1} /><Heart x={71} y={56} s={1.1} /><Grin y={66} /></Pip><Heart x={22} y={34} s={1.1} /><Heart x={100} y={28} s={1.5} /><Heart x={106} y={56} s={0.8} fill="#ff93b0" /></>,
  thanks: <Pip arms={false}><Happy y={49} /><Cheeks y={55} /><Heart x={60} y={78} s={3} /><Line d="M34 66q0 12 10 12M86 66q0 12-10 12" color={DEEP} width={7} /></Pip>,
  yay: <><Pip left="up" right="up"><Happy /><Grin /><Cheeks /></Pip><path d="M60 4l13 27H47z" fill="#ffc83d" /><Line d="M54 17l12 3M51 24l18 4" color="#ff4f7b" /><Dot x={60} y={5} r={4} fill="#ff4f7b" /><g><path d="M12 22l6 3-4 5z" fill="#26c08a" /><path d="M104 20l7 2-5 5z" fill="#ff4f7b" /><Dot x={26} y={14} r={3} fill="#4aa8ff" /><Dot x={96} y={12} r={3} fill="#26c08a" /><Dot x={9} y={52} r={3} fill="#ffb52e" /><Dot x={112} y={56} r={3} fill="#4aa8ff" /></g></>,
  sent: <><g transform="translate(4 -6)"><Pip legs={false} left="up" right="up" tilt={8}><Happy /><Grin /></Pip></g><path d="M10 92l102-24-44 36-12-10z" fill="#fff" stroke="#b9c1f2" strokeWidth="2" strokeLinejoin="round" /><path d="M56 94l56-26-44 36z" fill="#cfd7ff" /><Line d="M4 68h12M2 78h8" color={LIGHT} /></>,
  "got-it": <Pip arms={false}><Eyes y={49} look={0} /><Cheeks y={56} /><g><rect x="36" y="62" width="48" height="33" rx="4" fill="#e0a25a" /><path d="M36 66q0-4 4-4h40q4 0 4 4v6H36z" fill="#c9863c" /><path d="M56 62h8v14l-4-3-4 3z" fill="#fff" opacity=".85" /></g><Line d="M34 68q-3 12 8 13M86 68q3 12-8 13" color={DEEP} width={7} /></Pip>,
  secret: <Pip arms={false}><Eyes y={46} look={2} /><path d="M50 74v-5a10 9 0 0 1 20 0v5" fill="none" stroke="#c98a16" strokeWidth="5" /><rect x="40" y="72" width="40" height="27" rx="7" fill="#ffc83d" /><Dot x={60} y={82} r={4} /><path d="M58.500 83h3l1.500 9h-6z" fill={INK} /><Line d="M34 72q0 8 7 9M86 72q0 8-7 9" color={DEEP} width={7} /></Pip>,
  almost: <><Pip left="front" right="front"><Eyes y={50} look={2.5} /><Line d="M53 65h14" color="#fff" /><Tear x={83} y={34} /></Pip><rect x="14" y="83" width="92" height="14" rx="7" fill="#fff" stroke="#b9c1f2" strokeWidth="2" /><rect x="17" y="86" width="81" height="8" rx="4" fill="#26c08a" /></>,
  "too-big": <><Line d="M30 88q-14 2-20-4M90 88q14 2 20-4" color={DEEP} width={7} /><rect x="22" y="70" width="76" height="28" rx="14" fill={BODY} /><Line d="M42 78l8 5-8 4M78 78l-8 5 8 4" color="#fff" /><ellipse cx="60" cy="90" rx="6" ry="4" fill={INK} /><path d="M18 20q0-6 6-6h22l8 9h42q6 0 6 6v36q0 6-6 6H24q-6 0-6-6z" fill="#ffb52e" /><path d="M18 34h84v31q0 6-6 6H24q-6 0-6-6z" fill="#ffc83d" /><text x="60" y="59" textAnchor="middle" fontSize="18" fontWeight="800" fill="#a86a08">900 GB</text></>,
  final: <><Pip left="up" right="up"><Line d="M45 49q5 0 5 5t-5 5-5-5q0-9 9-9M75 49q5 0 5 5t-5 5-5-5q0-9 9-9" color="#fff" width={2.4} /><Line d="M51 70q3-5 6 0t6 0 6 0" color="#fff" /></Pip><Paper x={6} y={12} turn={-16} /><Paper x={90} y={6} turn={14} /><Paper x={48} y={2} turn={4} /><Paper x={16} y={72} turn={-24} /><Paper x={82} y={78} turn={-8} /><Paper x={46} y={76} turn={10} /></>,
  "no-wifi": <><Pip left="front" right="out" tilt={-5}><Happy /><Grin /><Cheeks /></Pip><g transform="translate(94 34)"><Line d="M-18-8q18-15 36 0M-11 0q11-9 22 0" color="#9aa3c7" width={4} /><Dot x={0} y={8} r={3.6} fill="#9aa3c7" /><Line d="M-15 12L15-18" color="#ff4f5e" width={4} /></g></>,
  coffee: <><Pip arms={false}><g fill="#fff"><path d="M43 55a7 7 0 0 0 14 0zM63 55a7 7 0 0 0 14 0z" /></g><Dot x={50} y={57.5} r={2.6} /><Dot x={70} y={57.5} r={2.6} /><Line d="M43 55h14M63 55h14" color={DEEP} /><Line d="M42 66q5 3 10 0M68 66q5 3 10 0" color={DEEP} width={2} /></Pip><path d="M42 70h36v18q0 9-9 9H51q-9 0-9-9z" fill="#fff" stroke="#b9c1f2" strokeWidth="2" /><Line d="M78 75q11 0 10 8t-11 7" color="#b9c1f2" width={4} /><path d="M46 74h28v4H46z" fill="#7a4a24" /><Heart x={60} y={87} s={0.9} /><Line d="M34 68q-2 14 8 15" color={DEEP} width={7} /><Line d="M50 26q-5-6 0-11t0-10M68 26q-5-6 0-11t0-10" color="#c4cbe8" /></>,
  cool: <Pip left="front" right="down" tilt={5}><path d="M38 48h44v5q0 10-10 10-9 0-11-9h-2q-2 9-11 9-10 0-10-10z" fill={INK} /><Line d="M43 52l6 6M66 52l6 6" color="#fff" width={2} /><Line d="M55 72q8 3 13-4" color="#fff" /></Pip>,
  oops: <><Pip arms={false}><Eyes y={54} look={-1} /><Dot x={60} y={71} r={4.5} /><Cheeks y={65} /></Pip><Line d="M34 66Q18 52 33 40M86 66Q102 52 87 40" color={DEEP} width={7} /><Line d="M60 3v11M60 23v.1" color="#ff4f5e" width={6} /></>,
  nooo: <><ellipse cx="60" cy="95" rx="50" ry="7" fill="#6fd0ff" /><Pip left="up" right="up"><Line d="M44 52l10 4M76 52l-10 4" color="#fff" /><path d="M43 58h9v29h-9zM68 58h9v29h-9z" fill="#6fd0ff" /><ellipse cx="60" cy="71" rx="7" ry="9" fill={INK} /></Pip></>,
  grr: <><g transform="translate(0 2)"><Pip left="front" right="front"><rect x="32" y="30" width="56" height="57" rx="19" fill="#ff4f5e" opacity=".55" /><Eyes y={56} /><Line d="M42 45l13 6M78 45l-13 6" width={4} /><path d="M50 68h20v8H50z" fill="#fff" stroke={INK} strokeWidth="2" /><Line d="M55 68v8M60 68v8M65 68v8" width={1.6} /></Pip></g><g fill="#c4cbe8"><circle cx="24" cy="28" r="7" /><circle cx="15" cy="20" r="5" /><circle cx="96" cy="28" r="7" /><circle cx="105" cy="20" r="5" /></g></>,
  monday: <><path d="M14 95q-6-9 8-12 10-3 10-18V50q0-19 28-19t28 19v15q0 15 10 18 14 3 8 12-3 5-46 5t-46-5z" fill={BODY} /><ellipse cx="46" cy="40" rx="9" ry="4" fill="#fff" opacity=".45" transform="rotate(-24 46 40)" /><g fill="#fff"><path d="M42 59a7 7 0 0 0 14 2zM64 61a7 7 0 0 0 14-2z" /></g><Dot x={50} y={62} r={2.4} /><Dot x={70} y={62} r={2.4} /><Line d="M52 78q8-6 17 1" color="#fff" /></>,
  zzz: <><Pip left="front" right="front" tilt={-6}><Line d="M44 55q5 5 11 0M65 55q5 5 11 0" color="#fff" /><ellipse cx="60" cy="68" rx="4" ry="3" fill={INK} /><Cheeks /><path d="M31 41q6-24 36-21l24-8-6 22q3 4 3 7-28-9-57 0z" fill="#4aa8ff" /><Dot x={92} y={12} r={5} fill="#fff" /></Pip><Line d="M98 44h9l-9 10h9" color={LIGHT} /><Line d="M110 26h6l-6 7h6" color={LIGHT} width={2.4} /></>,
};

/// One sticker by its id, with its words below the picture, or one that someone made.
export function Sticker({ id }) {
  if (typeof id === "object") return <OwnSticker sticker={id} />;
  const known = stickerOf(id);
  if (!known) return <em>A sticker from a newer Sharely. Reload the page to see it.</em>;
  return (
    <svg className="sticker" viewBox="0 0 120 124" role="img" aria-label={`Sticker: ${known.words} ${known.shows}`}>
      {PICTURES[id]}
      <text x="60" y="117" textAnchor="middle" fontSize={known.words.length > 12 ? 14 : 18} className="sticker-words">{known.words}</text>
    </svg>
  );
}
