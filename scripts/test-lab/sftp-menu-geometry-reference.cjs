const assert = require("node:assert/strict");

module.exports = async ({name, main, until, xdo, xid, press, chosen, marker, find, delay}) => {
  const panel = "document.querySelector('[role=menu][data-state=open]')";
  const snapshot = () => main(`(() => {
    const menu = ${panel};
    if (!menu) return null;
    const rect = el => {
      const r = el.getBoundingClientRect();
      return [r.x, r.y, r.width, r.height].map(Math.round);
    };
    const rows = [...menu.querySelectorAll('[role=menuitem]')];
    return {viewport:[innerWidth,innerHeight], panel:rect(menu), rows:rows.length,
      first:rows[0].textContent.trim(), last:rows.at(-1).textContent.trim(),
      focused:rows.find(n=>n===document.activeElement)?.textContent.trim(),
      lastBox:rect(rows.at(-1))};
  })()`);

  async function resize(width, height) {
    xdo("windowsize", xid, String(width), String(height));
    await until("window resized", () => main(`innerWidth===${width} && innerHeight===${height}`));
  }

  async function setView(view) {
    const needed = find('[aria-label="Switch to '+view+' view"]');
    const done = find('[aria-label="Switch to '+(view==="tree" ? "list" : "tree")+' view"]');
    await until("switched to "+view, async () => {
      if (await main("!!("+done+")")) return true;
      if (await main("!!("+needed+")")) await press(needed);
      await delay(100);
      return main("!!("+done+")");
    });
  }

  for (const view of ["list", "tree"]) {
    await setView(view);
    await press(chosen(marker), 3);
    await until("context opened", () => main("!!(" + panel + ")"));
    await main(`Promise.all((${panel}).getAnimations().map(a=>a.finished.catch(()=>{}))).then(()=>true)`);
    for (const [width, height] of [[1400, 900], [800, 520]]) {
      await resize(width, height);
      const initial = await snapshot();
      for (const [key,label] of [["End",initial.last],["Home",initial.first]]) {
        xdo("key", key);
        await until(key+" focused "+label, async () => (await snapshot())?.focused === label);
      }
      const info = await snapshot();
      const bottom = info.lastBox[1] + info.lastBox[3];
      if (height === 900) assert(bottom <= height);
      else assert(bottom > height); // The released Radix menu keeps its intrinsic height here.
      console.log(name, view, width+"x"+height, JSON.stringify(info));
    }
    await resize(1400, 900);
    await press("[...("+panel+").querySelectorAll('[role=menuitem]')].find(n=>n.textContent.trim().startsWith('Refresh'))");
    await until("refreshed and unmounted menu", () => main("!document.querySelector('[role=menu]')"));
    if (view === "tree") await setView("list");
  }
};
