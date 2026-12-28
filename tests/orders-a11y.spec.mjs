import { test, expect } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";

const ORDERS_DASHBOARD_HTML = `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width,initial-scale=1">
  <title>Orders dashboard</title>
  <style>
    body { font-family: system-ui, sans-serif; color: #241207; background: #E9E2D2; margin: 1rem; }
    a, button, select { display: inline-flex; align-items: center; min-height: 44px; min-width: 44px; }
    table { border-collapse: collapse; width: 100%; }
    th, td { border: 1px solid #241207; padding: 0.5rem; text-align: left; }
  </style>
</head>
<body>
  <a class="skip-link" href="#main">Skip to main content</a>
  <header>
    <nav aria-label="Orders">
      <a href="/api/sites/ws-a/site-1/reports/sales.csv">Download sales CSV</a>
    </nav>
  </header>
  <main id="main" tabindex="-1">
    <h1>Orders</h1>
    <table>
      <caption>Recent orders</caption>
      <thead>
        <tr>
          <th scope="col">Order</th>
          <th scope="col">Customer</th>
          <th scope="col">Payment</th>
          <th scope="col">Fulfilment</th>
          <th scope="col">Total</th>
          <th scope="col">Action</th>
        </tr>
      </thead>
      <tbody>
        <tr>
          <td>SWS-1001</td>
          <td>buyer@example.com</td>
          <td>paid</td>
          <td>unfulfilled</td>
          <td>25.00 USD</td>
          <td>
            <form method="POST" action="/api/sites/ws-a/site-1/orders/ord_1/fulfilment">
              <label for="st-ord_1">Status</label>
              <select id="st-ord_1" name="status">
                <option value="unfulfilled">Unfulfilled</option>
                <option value="packed">Packed</option>
                <option value="shipped">Shipped</option>
                <option value="delivered">Delivered</option>
              </select>
              <button type="submit">Update</button>
            </form>
          </td>
        </tr>
      </tbody>
    </table>
    <section aria-labelledby="review-heading">
      <h2 id="review-heading">Submit product review</h2>
      <div id="review-status" role="status" aria-live="polite"></div>
      <form method="POST" action="/api/reviews" aria-describedby="review-status">
        <label for="rev-author">Name</label>
        <input id="rev-author" name="author_name" type="text" required>
        <label for="rev-rating">Rating</label>
        <select id="rev-rating" name="rating" required>
          <option value="5">5</option>
          <option value="4">4</option>
          <option value="3">3</option>
          <option value="2">2</option>
          <option value="1">1</option>
        </select>
        <label for="rev-body">Review</label>
        <textarea id="rev-body" name="body" required></textarea>
        <div class="cf-turnstile" data-action="product_review"></div>
        <button type="submit">Submit review</button>
      </form>
    </section>
  </main>
  <footer><p>Solo Studio Orders</p></footer>
</body>
</html>`;

test("Studio orders dashboard and product review form pass wcag22aa", async ({ page }) => {
  await page.setContent(ORDERS_DASHBOARD_HTML);
  expect(await page.locator("h1").count()).toBe(1);
  const results = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
    .analyze();
  expect(results.violations).toEqual([]);
});
