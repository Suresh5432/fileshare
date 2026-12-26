import { useAction } from "../hooks/useAction.js";

/// A button that runs `action`, off meanwhile. What goes wrong is said to the user.
export function ActionButton({ action, children, ...rest }) {
  const [run, busy] = useAction(action);
  return <button type="button" {...rest} disabled={busy} onClick={() => run()}>{children}</button>;
}
