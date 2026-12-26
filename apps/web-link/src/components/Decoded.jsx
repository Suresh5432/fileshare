import { useDecoded } from "../hooks/useDecoded.js";

/// Text whose letters scramble, then resolve, the first time it is seen.
export function Decoded({ as: Tag = "span", children, ...rest }) {
  const [ref, settled, scrambled] = useDecoded(children);
  return <Tag ref={ref} {...rest}>{settled}{scrambled && <span className="scrambled">{scrambled}</span>}</Tag>;
}
