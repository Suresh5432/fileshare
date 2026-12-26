import { useAction } from "../hooks/useAction.js";

/// A button that runs `action`, off meanwhile. What goes wrong is said to the user.
export function ActionButton({ action, children, disabled, ...rest }) {
  const [run, busy] = useAction(action);
  return <button type="button" {...rest} disabled={busy || disabled} onClick={() => run()}>{children}</button>;
}
