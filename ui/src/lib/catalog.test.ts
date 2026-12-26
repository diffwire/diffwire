import { expect, it } from "vitest";
import { mount, unmount, flushSync } from "svelte";
import { isSource, label, newSource, save } from "./catalog";
import SourceFields from "./SourceFields.svelte";
import ImportPreview from "./ImportPreview.svelte";
import Product from "./Product.svelte";

it("shows unsafe URL feedback", () => {
  const source = newSource();
  source.url = "http://example.org";
  const target = document.createElement("div");
  const component = mount(SourceFields, { target, props: { source } });
  const body = target.innerHTML;
  unmount(component);
  expect(body).toContain('role="alert"');
  expect(body).toContain("Use an HTTPS URL");
});

it("previews merge without counting absent records and labels custom sources", () => {
  const preview = {
    catalog: { categories: [], sources: [newSource()] },
    summary: { added: 2, changed: 3, removed: 9 },
  };
  const container = document.createElement("div");
  const component = mount(ImportPreview, {
    target: container,
    props: { preview, busy: false, apply: () => {}, cancel: () => {} },
  });

  expect(container.querySelector(".stats")?.textContent).toContain("0 Removed");
  expect(container.textContent).toContain("Custom");
  const select = container.querySelector("select")!;
  select.value = "Replace";
  select.dispatchEvent(new Event("change"));
  flushSync();
  expect(container.querySelector(".stats")?.textContent).toContain("9 Removed");
  expect(
    container.querySelector("button.active")?.hasAttribute("disabled"),
  ).toBe(false);
  unmount(component);
});

it("places a Rust parser error on the specified selector and returns draft value", () => {
  const source = newSource();
  source.adapter = "html_scraper";
  const target = document.createElement("div");
  const component = mount(SourceFields, {
    target,
    props: { source, field: "body", error: "Invalid CSS selector" },
  });
  expect(
    target.querySelector('input[name="body"]')?.closest("label")?.textContent,
  ).toContain("Invalid CSS selector");
  expect(component.value().adapter).toBe("html_scraper");
  unmount(component);
});

it("renders a Custom badge for non-official sources", () => {
  const custom = { ...newSource(), id: "my-tool", name: "My Tool", official: false };
  const target = document.createElement("div");
  const component = mount(Product, { target, props: { source: custom } });
  const badge = target.querySelector(".badge.custom");
  expect(badge?.textContent?.trim()).toBe("Custom");
  unmount(component);
});

it("tells sources from categories for labels and saves", () => {
  const source = { ...newSource("https://atlas.example/"), name: "Atlas" };
  expect(source).toMatchObject({
    url: "https://atlas.example/",
    official_web_url: "https://atlas.example/",
  });
  const category = {
    id: "tools",
    label: "Tools",
    parent: null,
    sort_order: 0,
    followed: true,
  };
  expect(isSource(source)).toBe(true);
  expect(isSource(category)).toBe(false);
  expect([label(source), label(category)]).toEqual(["Atlas", "Tools"]);
  expect(save(source).kind).toBe("Source");
  expect(save(category).kind).toBe("Category");
});
