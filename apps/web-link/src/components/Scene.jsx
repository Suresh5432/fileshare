import { HubIcon } from "./Icons.jsx";

/// Devices around a glowing hub, in plain elements and CSS (`styles/scene.css`).
export function Scene({ label }) {
  return (
    <div className="scene" {...(label ? { role: "img", "aria-label": label } : { "aria-hidden": true })}>
      <div className="stage" aria-hidden="true">
        <div className="ring" />
        <div className="ring inner" />
        <svg className="beams" viewBox="0 0 100 100">
          <path d="M50 50 C 38 44, 28 36, 15 32" />
          <path d="M50 50 C 62 42, 72 30, 82 20" />
          <path d="M50 50 C 40 60, 32 70, 22 76" />
          <path d="M50 50 C 62 58, 70 68, 80 74" />
        </svg>
        <div className="device phone" />
        <div className="device tablet" />
        <div className="device laptop" />
        <div className="device desktop" />
        <div className="chip doc">DOC</div>
        <div className="chip vid">MP4</div>
        <div className="chip zip">ZIP</div>
        <div className="chip img">JPG</div>
        <div className="hub"><HubIcon /></div>
      </div>
    </div>
  );
}
