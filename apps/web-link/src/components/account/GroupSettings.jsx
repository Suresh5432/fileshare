import { Toggle } from "../Toggle.jsx";

/// What a group's admin decides. `settings` is `{ public, admin_only }`; `onChange` gets
/// what changed. `id` starts the ids of the fields.
export const GroupSettings = ({ id, settings, busy, onChange }) => (
  <div className="form group-settings">
    <div className="segmented" role="group" aria-label="Who can join">
      {[[false, "Private"], [true, "Public"]].map(([value, label]) => (
        <button key={label} type="button" id={`${id}-${label.toLowerCase()}`} aria-pressed={settings.public === value} disabled={busy}
          onClick={() => { if (settings.public !== value) onChange({ public: value }); }}>{label}</button>
      ))}
    </div>
    <p className="note">{settings.public ? "The admin's friends can find it and join without an invitation, and read what is written from then on. Nobody else can see it."
      : "Only people the admin invites can join."}</p>
    <Toggle id={`${id}-admin-only`} label="Only the admin can send" note="The others read messages and get files." checked={settings.admin_only} disabled={busy}
      onChange={({ target }) => onChange({ admin_only: target.checked })} />
  </div>
);
