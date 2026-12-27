const assert = require('node:assert/strict');
const { readFileSync, writeFileSync } = require('node:fs');
const { join } = require('node:path');

function inspect(selector) {
  const root = window.fixtureContent;
  const button = root.querySelector(selector);
  const image = button.querySelector('img');
  const style = getComputedStyle(image);
  const rect = image.getBoundingClientRect();
  const x = Math.floor(rect.x + rect.width / 2), y = Math.floor(rect.y + rect.height / 2);
  if (!image.naturalWidth || image.tabIndex >= 0 || !button.contains(root.elementFromPoint(x,y)))
    throw Error('Missing, obscured or focusable image');
  return {
    x,y, id: button.dataset.netcattyRemoteNode, imageId: image.dataset.netcattyRemoteNode, alt: image.alt,
    hovered: button.matches(':hover'), display: getComputedStyle(image.parentElement).display,
    filter: style.filter, transform: style.transform, vertical: style.verticalAlign,
    buttonFilter: getComputedStyle(button).filter,
    clicks: window.iconEvents.filter(e => e.type === 'click').map(e => e.nodeId),
  };
}

module.exports = async ({window:win, wc, css, images, fixtures, output, language}) => {
  const records = [];
  wc.debugger.attach('1.3');
  const mouse = (type,x,y) => wc.debugger.sendCommand('Input.dispatchMouseEvent',
    {type,x,y,...(type === 'mouseMoved' ? {} : {button:'left',clickCount:1})});
  try {
    for (const theme of ['light','dark']) for (const width of [760,1100]) {
      win.setContentSize(width, 760);
      for (const [name,stage,selector] of [
        ['primary','01-welcome','.ndb-sidebar-actions .ndb-btn-primary'],
        ['back','04-neo4j','.ndb-icon-flip'],
      ]) {
        await mouse('mouseMoved', 1, 1);
        const tree = JSON.parse(readFileSync(join(fixtures,theme,stage+'.json')));
        const data = {tree, css, assets:images(tree), theme, locale:language};
        await wc.executeJavaScript('window.renderFixture('+JSON.stringify(data)+')');
        const measure = () => wc.executeJavaScript('('+inspect.toString()+')('+JSON.stringify(selector)+')');
        const save = async suffix => writeFileSync(join(output,[name+suffix,width,theme].join('-')+'.png'),
          (await wc.capturePage()).toPNG({scaleFactor:2}));
        const before = await measure();
        assert.equal(before.hovered,false);
        await save('');
        await mouse('mouseMoved',before.x,before.y);
        await new Promise(done => setTimeout(done,100));
        const hover = await measure();
        assert.equal(hover.hovered,true);
        await save('-hover');
        await mouse('mousePressed',before.x,before.y);
        await mouse('mouseReleased',before.x,before.y);
        const after = await measure();
        console.log(name, theme, width, after);
        assert(before.id && before.imageId);
        assert.deepEqual(after.clicks,[before.imageId]);
        records.push({name,theme,width,before,hover,after});
      }
    }
    writeFileSync(join(output,'icons.json'),JSON.stringify(records,null,2));
  } finally {
    wc.debugger.detach();
  }
};
