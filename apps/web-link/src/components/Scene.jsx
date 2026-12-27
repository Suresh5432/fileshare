/// A file being sent, and one that has arrived, on panes of glass. An example in plain
/// elements and CSS (`styles/scene.css`).
export function Scene({ label }) {
  return (
    <div className="scene" {...(label ? { role: "img", "aria-label": label } : { "aria-hidden": true })}>
      <div className="stage" aria-hidden="true">
        <div className="glass sample-type video">MP4</div>
        <div className="glass sample-send">
          <h3>Send</h3>
          <div className="sample-file">
            <span className="badge">JPG</span>
            <div>
              <strong>Holiday photo.jpg</strong>
              <small>1.7 MB of 2.4 MB</small>
              <div className="progress"><div className="bar" /></div>
            </div>
            <strong>72%</strong>
          </div>
          <div className="sample-people">
            <span><i>M</i>Mia</span><span><i>R</i>Robin</span><span><i>S</i>Sunny</span>
          </div>
        </div>
        <div className="glass sample-get">
          <h3>From Sunny</h3>
          <div className="sample-file">
            <span className="badge">PDF</span>
            <div><strong>Travel plan.pdf</strong><small>800 KB</small></div>
            <p>✓ Saved to downloads</p>
          </div>
        </div>
        <div className="glass sample-type zip">ZIP</div>
      </div>
    </div>
  );
}
