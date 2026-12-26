/// A page of text on one card.
export function Document({ title, children }) {
  return (
    <main className="card wide">
      <p className="brand"><a href="/">Sharely</a></p>
      <h1>{title}</h1>
      {children}
    </main>
  );
}
