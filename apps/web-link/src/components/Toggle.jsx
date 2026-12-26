/// An on/off switch whose knob stretches as it slides: its front edge leaves first.
export const Toggle = ({ label, note, ...rest }) => (
  <label className="toggle-row">
    <span>{label}{note && <small>{note}</small>}</span>
    <input type="checkbox" role="switch" className="toggle" {...rest} />
  </label>
);
