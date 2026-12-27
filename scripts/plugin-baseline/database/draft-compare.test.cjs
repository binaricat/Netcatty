const assert = require('node:assert/strict');
const {test} = require('node:test');
const {visualField, buttonEdges, ringPixels, compareSelection} = require('./draft-compare.cjs');

function screen() {
  const stride = 800;
  const data = Buffer.alloc(stride * 160);
  function fill(x,y,w,h) {
    for (let row = 2*y; row < 2*(y+h); row++)
      data.fill(255, row*stride + x*8, row*stride + (x+w)*8);
  }
  return {stride,data,fill};
}

test('blank pixels fail even when the native field value is correct', () => {
  const a = screen(), b = screen();
  const inner = {x:10, y:14, width:60, height:18, hint:'', value:'Demo'};
  const ref = {x:4,y:10,width:74,height:26,inner,value:'Demo',hint:''};
  const body = {x:0,y:0,width:100,height:70};
  a.fill(10,20,25,8);
  assert.deepEqual(visualField(a,b,ref,inner,body).failures,['ink']);
  b.fill(10,20,25,8);
  assert.deepEqual(visualField(a,b,ref,inner,body).failures,[]);
  assert.deepEqual(visualField(a,b,ref,{...inner,width:66},body).failures,['geometry']);
  assert.deepEqual(visualField(a,b,ref,{...inner,value:''},body).failures,['content']);
  assert.ok(visualField(a,b,ref,{...inner,y:58},body).failures.includes('clipped'));
});
test('a partial field is not counted as covered', () => {
  const body = {x:0,y:5,width:100,height:40};
  const inner = {x:10,y:34,width:40,height:16};
  const ref = {x:5,y:30,width:50,height:24,inner};
  assert.equal(visualField(screen(),screen(),ref,inner,body).visible,false);
});
test('same-width ellipsis does not count as the final digit', () => {
  const rect = {x:4,y:10,width:80,height:32};
  const a = screen(), b = screen();
  a.fill(15,20,38,10);
  b.fill(15,20,31,10);
  b.fill(48,28,5,2);
  assert.ok(compareSelection(a,a,rect).ok);
  assert.ok(!compareSelection(a,b,rect).ok);
});
test('a partial extra character fails even with the final digit intact', () => {
  const rect = {x:4,y:10,width:80,height:32};
  const a = screen(), b = screen();
  a.fill(15,20,38,10);
  b.fill(15,20,38,10);
  b.fill(54,20,2.5,10);
  assert.equal(compareSelection(a,b,rect).delta, 3.5);
  assert.ok(!compareSelection(a,b,rect).ok);
});
test('correctly measures a narrow button and a button shifted inwards', () => {
  const box = {x:22, y:20, width:48, height:28};
  for (const dx of [0, 6.5]) {
    const a = screen();
    a.fill(22+dx,20,48-dx,28);
    assert.deepEqual(buttonEdges(a,box),[22+dx,70]);
  }
});
test('the swatch cannot pass as its own selection ring', () => {
  const box = {x:20, y:20, width:20, height:20, color:'rgb(255, 255, 255)'};
  const a = screen();
  a.fill(26,26,8,8);
  assert.equal(ringPixels(a,box),0);
  a.fill(28,16,4,2);
  assert.ok(ringPixels(a,box)>0);
});
