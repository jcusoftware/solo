// v0.8.0 core bookings API, security header, and WCAG 2.2 AA verification.
import { test, expect } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";

const WCAG_TAGS = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"];

test("GET /api/bookings/resources returns public metadata with security headers", async ({ request }) => {
  const res = await request.get("/api/bookings/resources");
  expect(res.status()).toBe(200);
  expect(res.headers()["x-content-type-options"]).toBe("nosniff");
  expect(res.headers()["x-frame-options"]).toBe("DENY");
  expect(res.headers()["cache-control"]).toBe("no-store");
  const body = await res.json();
  expect(body.timezone).toBeTruthy();
  expect(Array.isArray(body.resources)).toBe(true);
  expect(Array.isArray(body.services)).toBe(true);
  expect(JSON.stringify(body)).not.toContain("sealed_payload");
});

test("booking page passes WCAG 2.2 AA axe scan and keyboard focus checks", async ({ page }) => {
  await page.route("https://challenges.cloudflare.com/**", (route) => route.abort());
  await page.goto("/book-a-call", { waitUntil: "domcontentloaded" });
  const { violations } = await new AxeBuilder({ page }).withTags(WCAG_TAGS).analyze();
  expect(
    violations.map(({ id, nodes }) => `${id}: ${nodes.map((n) => n.target.join(" ")).join(", ")}`),
  ).toEqual([]);
  await expect(page.getByRole("heading", { level: 1 })).toHaveCount(1);
  await expect(page.getByRole("main")).toHaveCount(1);
  const dateInput = page.getByLabel("Date (required)");
  await dateInput.focus();
  await expect(dateInput).toBeFocused();
});

test("booking cancel endpoint fails closed without valid signed token", async ({ request }) => {
  const res = await request.post("/api/bookings/cancel", {
    form: { booking_ref: "bk_fake123", token: "0".repeat(64) },
  });
  expect([403, 503]).toContain(res.status());
  expect(res.headers()["x-content-type-options"]).toBe("nosniff");
});
