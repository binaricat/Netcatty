const assert = require('node:assert/strict');

// The last action on the dashboard has a filled background. Sample the
// unlettered strip above the icon, below its rounded corners. The toolbar
// wraps to a second row only in the narrow fixture. All units here are 2x.
function actionEdges(bitmap, width, name) {
  const stride = width * 2 * 4;
  const y = width === 760 ? 224 : 173;
  const row = bitmap.subarray(y * stride, (y + 1) * stride);
  const filled = x => [0, 1, 2].some(i => Math.abs(row[4 * x + i] - row[stride - 4 + i]) > 2);
  let right = 2 * width;
  while (right > 0 && !filled(right - 1)) right--;
  let left = right;
  while (left > 0 && filled(left - 1)) left--;
  assert(left > width && right - left > 200, name + ' missing dashboard action');
  return { left, right };
}

function checkDashboardAction(reference, actual, width, name) {
  const expected = actionEdges(reference, width, name + ' reference');
  const seen = actionEdges(actual, width, name);
  for (const edge of ['left', 'right']) {
    assert(Math.abs(seen[edge] - expected[edge]) <= 1,
      name + ' dashboard action ' + edge + ' at ' + seen[edge] + ', expected ' + expected[edge]);
  }
  return { expected, seen };
}

module.exports = { checkDashboardAction };
