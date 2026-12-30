import { useState } from 'react';

export function Example() {
  const [changed, swap] = useState(false);
  const depth = changed ? 3 : 1;
  const fraction = changed ? 2 / 3 : 1 / 3;
  return <section className={changed ? 'after' : 'before'}>
    <div className="frame"><div className="gallery">
      <div className="photo" />
      <aside />
      <div className="photo" />
    </div></div>
    <div className="word">Gallery</div>
    <div className="listing"><span>00000000</span></div>
    <div className="row"><span>11111111</span><span className="marker" /></div>
    <div className="row"><span>88888888</span><span className="marker" /></div>
    <button title="Swap" onClick={() => swap(!changed)}>Swap</button>
    <span>{changed ? 'Updated' : 'Ready'}</span>
    <input readOnly type="text" value={changed ? 'Search titles, authors, dates' : ''}
      placeholder="Search titles, authors, dates" />
    <input type="search" value="" onChange={() => {}} placeholder="Find images by name, title or tag iiiiiiiiiiiiiiiiiiiii" />
    <div className="strip">
      <div className="fixed" />
      <div className="slot">
        <span className="decoration" />
        <input readOnly type="text" value="" />
      </div>
      <div className="edge" />
    </div>
    <div style={{paddingLeft: `${depth * 18}px`}}>
      <div className="track">
        <div className="fill" style={{width: `${fraction * 100}%`, height: `${depth * 6}px`}} />
      </div>
    </div>
    <table>
      <thead><tr><th/><th/><th/></tr></thead>
      <tbody>
        <tr><td colSpan={2}/><td/></tr>
        <tr><td colSpan={3}/></tr>
      </tbody>
    </table>
    <div className="checks">
      {[13, 14, 16, 20, 50].map(size =>
        <div key={size} className={'size-' + size}>
          <input type="checkbox" readOnly checked={!changed} className="violet" />
          <input type="checkbox" readOnly checked={!changed} className="bright" />
          <input type="checkbox" disabled checked={!changed} className="violet" />
          <input type="checkbox" readOnly checked={!changed} />
        </div>
      )}
    </div>
  </section>;
}
