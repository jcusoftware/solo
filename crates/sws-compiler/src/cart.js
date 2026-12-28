(() => {
  const root = document.querySelector("[data-sws-cart-view]");
  if (!root) return;
  const endpoint = root.getAttribute("data-sws-cart-view") || "/api/cart";
  const fmt = (minor, cur) => {
    const val = (Number(minor || 0) / 100).toFixed(2);
    return cur === "USD" ? `$${val}` : cur === "GBP" ? `£${val}` : cur === "EUR" ? `€${val}` : `${val} ${cur || "USD"}`;
  };
  const render = (data) => {
    if (!data || !Array.isArray(data.items) || data.items.length === 0) {
      root.innerHTML = "<p>Your cart is empty.</p>";
      return;
    }
    const cur = data.currency || "USD";
    const rows = data.items
      .map(
        (it) =>
          `<li><strong>${it.title}</strong> (${it.sku}) &times; ${it.quantity} — ${fmt(it.line_total_minor, cur)}</li>`,
      )
      .join("");
    root.innerHTML =
      `<ul class="sws-cart-items">${rows}</ul>` +
      `<dl class="sws-cart-totals">` +
      `<dt>Subtotal</dt><dd>${fmt(data.subtotal_minor, cur)}</dd>` +
      `<dt>Discount</dt><dd>-${fmt(data.discount_minor, cur)}</dd>` +
      `<dt>Shipping</dt><dd>${fmt(data.shipping_minor, cur)}</dd>` +
      `<dt>Tax</dt><dd>${fmt(data.tax_minor, cur)}</dd>` +
      `<dt>Gift card</dt><dd>-${fmt(data.gift_card_minor, cur)}</dd>` +
      `<dt>Total</dt><dd><strong>${fmt(data.total_minor, cur)}</strong></dd>` +
      `</dl>`;
  };
  fetch(endpoint, { headers: { Accept: "application/json" }, credentials: "same-origin" })
    .then((r) => (r.ok ? r.json() : null))
    .then(render)
    .catch(() => {});
})();
