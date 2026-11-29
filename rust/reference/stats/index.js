// Extracted from dota2-tracker-dashboard/gsi-server/server.js, computeNetWorth.
// Only change: captured itemCostCache is passed as an explicit argument so the
// function can be recorded independently of the HTTP server and remote API.
/** @param {object} raw @param {object} itemCostCache @returns {number} */
function computeNetWorth(raw, itemCostCache) {
  const gold = (raw.player && typeof raw.player.gold === 'number') ? raw.player.gold : 0;
  let itemsValue = 0;
  const items = raw.items || {};
  for (const k of Object.keys(items)) {
    const name = items[k] && items[k].name;
    if (!name || name === 'empty') continue;
    const cost = itemCostCache[name.replace(/^item_/, '')];
    if (typeof cost === 'number') itemsValue += cost;
  }
  return gold + itemsValue;
}
module.exports = { computeNetWorth };
