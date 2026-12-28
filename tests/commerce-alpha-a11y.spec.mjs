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
  ".svg": "image/svg+xml",
  ".xml": "application/xml",
  ".txt": "text/plain; charset=utf-8",
};

const FIXTURE = {
  schema_version: 1,
  slug: "commerce-demo",
  name: "Shirlington Hearth Shop",
  locale: "en-US",
  base_url: "https://shop.shirlington-hearth.example",
  tokens: {
    colors: {
      ink: "#241207",
      paper: "#E9E2D2",
      accent: "#7A3418",
    },
    fonts: {
      body: "system-ui, -apple-system, sans-serif",
      heading: "Georgia, serif",
    },
    contrast_pairs: [
      { foreground: "ink", background: "paper", min_ratio: 4.5, usage: "body" },
    ],
  },
  commerce: {
    enabled: true,
    currency: "USD",
    shop_path: "/shop",
    cart_path: "/cart",
    visitor_identity_enabled: true,
    oauth_providers: ["github", "google"],
    magic_link_enabled: true,
  },
  collections: [
    {
      uid: "col.products",
      id: "products",
      name: "Shop",
      kind: "products",
      description: "Fictional pantry goods for Solo commerce tests.",
      fields: [
        {
          name: "description",
          label: "Description",
          kind: "text",
          required: false,
        },
      ],
      routing: {
        list_path: "/shop",
        detail_pattern: "/shop/{slug}",
        page_size: 12,
      },
      items: [
        {
          uid: "item.coffee",
          slug: "hearth-roast",
          title: "Hearth Roast Coffee",
          summary: "Small-batch fictional coffee.",
          draft: false,
          fields: {
            description: "Whole bean fictional coffee roasted in small batches.",
            variants: [
              {
                sku: "COFFEE-12OZ",
                title: "12 oz Whole Bean",
                price_minor: 1600,
                in_stock: true,
                track_inventory: true,
              },
              {
                sku: "COFFEE-2LB",
                title: "2 lb Bag",
                price_minor: 3200,
                in_stock: false,
                track_inventory: true,
              },
            ],
          },
        },
        {
          uid: "item.mug",
          slug: "stoneware-mug",
          title: "Stoneware Mug",
          summary: "Hand-thrown fictional mug.",
          draft: false,
          fields: {
            description: "Out-of-stock fictional mug test item.",
            variants: [
              {
                sku: "MUG-CLAY",
                title: "Clay Glaze",
                price_minor: 2800,
                in_stock: false,
                track_inventory: true,
              },
            ],
          },
        },
      ],
    },
  ],
  pages: [
    {
      id: "home",
      route: { kind: "static", path: "/" },
      title: "Home",
      description: "Fictional commerce demo home.",
      body: [
        {
          type: "element",
          uid: "el.skip",
          tag: "a",
          classes: ["skip-link"],
          attrs: { href: "#main" },
          children: [{ type: "text", uid: "tx.skip", value: "Skip to main content" }],
        },
        {
          type: "element",
          uid: "el.header",
          tag: "header",
          children: [
            {
              type: "element",
              uid: "el.nav",
              tag: "nav",
              attrs: { "aria-label": "Primary" },
              children: [
                {
                  type: "element",
                  uid: "el.shop-link",
                  tag: "a",
                  attrs: { href: "/shop" },
                  children: [{ type: "text", uid: "tx.shop", value: "Shop" }],
                },
              ],
            },
          ],
        },
        {
          type: "element",
          uid: "el.main",
          tag: "main",
          attrs: { id: "main", tabindex: "-1" },
          children: [
            {
              type: "element",
              uid: "el.h1",
              tag: "h1",
              children: [{ type: "text", uid: "tx.h1", value: "Shirlington Hearth Shop" }],
            },
          ],
        },
        {
          type: "element",
          uid: "el.footer",
          tag: "footer",
          children: [
            {
              type: "element",
              uid: "el.fp",
              tag: "p",
              children: [{ type: "text", uid: "tx.fp", value: "Fictional commerce demo." }],
            },
          ],
        },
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
      const ext = path.extname(filePath);
      res.writeHead(200, { "Content-Type": MIME[ext] || "application/octet-stream" });
      fs.createReadStream(filePath).pipe(res);
    });
    server.listen(0, "127.0.0.1", () => {
      const addr = server.address();
      resolve({ server, baseUrl: `http://127.0.0.1:${addr.port}` });
    });
  });
}

test.describe("v0.7.0-alpha.1 commerce & visitor sign-in a11y (wcag22aa)", () => {
  let tmpDir;
  let outDir;
  let server;
  let baseUrl;

  test.beforeAll(async () => {
    tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "sws-commerce-a11y-"));
    const inputPath = path.join(tmpDir, "site.json");
    outDir = path.join(tmpDir, "public");
    fs.writeFileSync(inputPath, JSON.stringify(FIXTURE, null, 2));
    execFileSync("cargo", ["run", "-q", "-p", "sws-cli", "--", "build", inputPath, outDir], {
      cwd: ROOT,
      stdio: "inherit",
    });
    const started = await startStaticServer(outDir);
    server = started.server;
    baseUrl = started.baseUrl;
  });

  test.afterAll(() => {
    server?.close();
    if (tmpDir) fs.rmSync(tmpDir, { recursive: true, force: true });
  });

  for (const route of ["/shop/", "/shop/hearth-roast/", "/shop/stoneware-mug/", "/account/sign-in/"]) {
    test(`zero wcag22aa violations on ${route}`, async ({ page }) => {
      await page.goto(`${baseUrl}${route}`);
      const h1Count = await page.locator("h1").count();
      expect(h1Count).toBe(1);
      const results = await new AxeBuilder({ page })
        .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
        .analyze();
      expect(results.violations).toEqual([]);
    });
  }

  test("product detail emits valid Product JSON-LD and out-of-stock status", async ({ page }) => {
    await page.goto(`${baseUrl}/shop/hearth-roast/`);
    const ldText = await page.locator('script[type="application/ld+json"]').first().textContent();
    const ld = JSON.parse(ldText);
    expect(ld["@type"]).toBe("Product");
    expect(ld.offers["@type"]).toBe("AggregateOffer");

    await page.goto(`${baseUrl}/shop/stoneware-mug/`);
    await expect(page.locator("[data-sws-out-of-stock='true']")).toContainText("Out of stock");
  });
});
