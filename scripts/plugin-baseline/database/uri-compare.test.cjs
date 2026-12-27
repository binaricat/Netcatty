const {test} = require('node:test');
const assert = require('node:assert/strict');
const {paint, validMask} = require('./uri-compare.cjs');

function synthetic(count, inkWidth=6, inkHeight=6) {
  const stride = 180*4;
  const data = Buffer.alloc(stride*64);
  for(let i=0;i<count;i++) {
    for(let y=28;y<28+inkHeight;y++) {
      const x = 16 + i*14;
      data.fill(255, y*stride + x*4, y*stride + (x+inkWidth)*4);
    }
  }
  return paint({stride,data},{x:0,y:0,width:90,height:32});
}

test('a blank field is only valid when the password has been cleared',()=>{
  assert.ok(validMask(synthetic(0),0));
  assert.ok(!validMask(synthetic(0),6));
  assert.ok(!validMask(synthetic(6),0));
});
test('a missing character or a literal tall glyph fails',()=>{
  assert.ok(validMask(synthetic(6),6));
  assert.ok(!validMask(synthetic(5),6));
  assert.ok(!validMask(synthetic(6,4,18),6));
});
test('equal lengths with different glyphs change the mask fingerprint',()=>{
  const a = synthetic(6), b=synthetic(6,8);
  assert.ok(validMask(a,6) && validMask(b,6));
  assert.notEqual(a.footprint,b.footprint);
  assert.equal(a.footprint,synthetic(6).footprint);
});
