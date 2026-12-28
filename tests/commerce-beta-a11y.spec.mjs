import { test, expect } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";

const ROOT = path.resolve(import.meta.dirname, "..");

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".json": "application/json; charset=utf-8",
};

const FIXTURE = {
  schema_version: 1,
  slug: "commerce-beta-demo",
  name: "Shirlington Hearth Shop",
  locale: "en-US",
  base_url: "https://shop.shirlington-hearth.example",
  tokens: {
    colors: { ink: "#241207", paper: "#E9E2D2", accent: "#7A3418" },
    fonts: { body: "system-ui, -apple-system, sans-serif", heading: "Georgia, serif" },
    contrast_pairs: [{ foreground: "ink", background: "paper", min_ratio: 4.5, usage: "body" }],
  },
  commerce: {
    enabled: true,
    currency: "USD",
    shop_path: "/shop",
    cart_path: "/cart",
    visitor_identity_enabled: true,
    oauth_providers: ["github"],
    magic_link_enabled: false,
  },
  collections: [
    {
      uid: "col.products",
      id: "products",
      name: "Shop",
      kind: "products",
      fields: [{ name: "description", label: "Description", kind: "text", required: false }],
      routing: { list_path: "/shop", detail_pattern: "/shop/{slug}", page_size: 12 },
      items: [
        {
          uid: "item.coffee",
          slug: "hearth-roast",
          title: "Hearth Roast Coffee",
          draft: false,
          fields: {
            description: "Whole bean fictional coffee.",
            variants: [{ sku: "COFFEE-12OZ", title: "12 oz", price_minor: 1600, in_stock: true }],
          },
        },
      ],
    },
  ],
  pages: [
    {
      id: "home",
      route: { kind: "static", path: "/" },
      title: "Shirlington Hearth Shop",
      description: "Fictional commerce beta demo home page.",
      body: [
        {
          type: "element",
          uid: "el.skip",
          tag: "a",
          classes: ["skip-link"],
          attrs: { href: "#main" },
          children: [{ type: "text", uid: "tx.skip", value: "Skip to main content" }],
        },
        { type: "element", uid: "el.header", tag: "header", children: [] },
        {
          type: "element",
          uid: "el.main",
          tag: "main",
          attrs: { id: "main", tabindex: "-1" },
          children: [{ type: "element", uid: "el.h1", tag: "h1", children: [{ type: "text", uid: "tx.h1", value: "Shop" }] }],
        },
        { type: "element", uid: "el.footer", tag: "footer", children: [] },
      ],
    },
  ],
};

function startStaticServer(dir) {
  return new Promise((resolve) => {
    const server = http.createServer((req, res) => {
      const urlPath = (req.url || "/").split("?")[0];
      let filePath = path.join(dir, urlPath);
      if (fs.existsSync(filePath) && fs.statSync(filePath).isDirectory()) {
        filePath = path.join(filePath, "index.html");
      }
      if (!fs.existsSync(filePath) || !filePath.startsWith(dir)) {
        res.writeHead(404);
        res.end("Not Found");
        return;
      }
      res.writeHead(200, { "Content-Type": MIME[path.extname(filePath)] || "application/octet-stream" });
      fs.createReadStream(filePath).pipe(res);
    });
    server.listen(0, "127.0.0.1", () => resolve({ server, baseUrl: `http://127.0.0.1:${server.address().port}` }));
  });
}

test.describe("v0.7.0-beta.1 cart & no-JS form a11y (wcag22aa)", () => {
  let tmpDir;
  let server;
  let baseUrl;

  test.beforeAll(async () => {
    tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "sws-commerce-beta-a11y-"));
    const inputPath = path.join(tmpDir, "site.json");
    const outDir = path.join(tmpDir, "public");
    fs.writeFileSync(inputPath, JSON.stringify(FIXTURE, null, 2));
    execFileSync("cargo", ["run", "-q", "-p", "sws-cli", "--", "build", inputPath, outDir], { cwd: ROOT, stdio: "inherit" });
    const started = await startStaticServer(outDir);
    server = started.server;
    baseUrl = started.baseUrl;
  });

  test.afterAll(() => {
    server?.close();
    if (tmpDir) fs.rmSync(tmpDir, { recursive: true, force: true });
  });

  for (const route of ["/shop/", "/shop/hearth-roast/", "/cart/"]) {
    test(`zero wcag22aa violations on ${route}`, async ({ page }) => {
      await page.goto(`${baseUrl}${route}`);
      expect(await page.locator("h1").count()).toBe(1);
      const results = await new AxeBuilder({ page })
        .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
        .analyze();
      expect(results.violations).toEqual([]);
    });
  }

  test("add-to-cart works as plain HTML form without Turnstile blocker", async ({ page }) => {
    await page.goto(`${baseUrl}/shop/hearth-roast/`);
    const form = page.locator('form[action="/api/cart/items"]');
    await expect(form).toHaveAttribute("method", "POST");
    await expect(form.locator(".cf-turnstile")).toHaveCount(0);
  });

  test("cart page requires Turnstile on checkout form", async ({ page }) => {
    await page.goto(`${baseUrl}/cart/`);
    const checkoutForm = page.locator('form[action="/api/commerce/checkout"]');
    await expect(checkoutForm).toHaveAttribute("method", "POST");
    await expect(checkoutForm.locator(".cf-turnstile")).toHaveCount(1);
  });
});
