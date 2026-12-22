<script lang="ts">
  import { untrack } from "svelte";
  import type { Source_Serialize as Source, Adapter } from "./bindings";
  import { library as lib } from "./state.svelte";
  let {
    source,
    field = null,
    error = "",
  }: { source: Source; field?: string | null; error?: string } = $props();
  let draft = $state(untrack(() => $state.snapshot(source)));
  let useRepo = $state(untrack(() => !!source.repo));
  let repository = $derived(draft.adapter === "github_releases" && useRepo);
  const adapters: Record<Adapter, string> = {
    rss_atom: "RSS / Atom",
    github_releases: "GitHub releases",
    github_changelog: "Markdown changelog",
    github_dir_changelogs: "GitHub changelog directory",
    html_scraper: "HTML scraper",
  };
  let html = $derived(draft.adapter === "html_scraper");
  const initial = untrack(() => source.product_filter);
  let selectors = $state(
    untrack(() =>
      source.selectors
        ? {
            entry: source.selectors.entry,
            title: source.selectors.title,
            body: source.selectors.body,
            date: source.selectors.date ?? null,
            link: source.selectors.link ?? null,
            version: source.selectors.version ?? null,
            split_heading: source.selectors.split_heading ?? null,
          }
        : {
            entry: "",
            title: "",
            body: "",
            date: null,
            link: null,
            version: null,
            split_heading: null,
          },
    ),
  );
  let include = $state(initial?.include_keywords.join("\n") ?? "");
  let exclude = $state(initial?.exclude_keywords.join("\n") ?? "");
  let tagPattern = $state(initial?.tag_regex ?? "");
  let pattern = $state(initial?.heading_regex ?? "");
  let tag = $state(initial?.tag_selector ?? "");
  let category = $state(initial?.feed_category ?? "");
  const lines = (value: string) =>
    value
      .split("\n")
      .map((word) => word.trim())
      .filter(Boolean);
  export function value(): Source {
    const filter = {
      group_daily: (draft.adapter === "rss_atom" || html) && !!initial?.group_daily,
      include_keywords: lines(include),
      exclude_keywords: lines(exclude),
      tag_regex: (draft.adapter === "github_releases" && tagPattern) || null,
      heading_regex: pattern || null,
      tag_selector: (html && tag) || null,
      feed_category: (draft.adapter === "rss_atom" && category) || null,
      // Parsing settings without form fields travel with the source unchanged.
      article_expansion: (draft.adapter === "rss_atom" && initial?.article_expansion) || undefined,
      security_bulletin: (draft.adapter === "rss_atom" && initial?.security_bulletin) || undefined,
    };
    return {
      ...draft,
      repo: repository ? draft.repo : null,
      url: repository ? null : draft.url,
      refresh_minutes: draft.refresh_minutes ?? null,
      selectors: html
        ? {
            entry: selectors.entry,
            title: selectors.title,
            body: selectors.body,
            date: selectors.date || undefined,
            link: selectors.link || undefined,
            version: selectors.version || undefined,
            split_heading: selectors.split_heading || undefined,
          }
        : null,
      product_filter: Object.values(filter).some((value) => typeof value === "boolean" ? !!value : Array.isArray(value) || typeof value === "string" ? value.length : !!value)
        ? filter
        : null,
    };
  }
</script>

{#snippet feedback(key: string)}
  {#if field === key}<small role="alert">{error}</small>{/if}
{/snippet}
{#snippet urlFeedback(key: string, value: string | null)}
  {#if field === key}{@render feedback(key)}{:else if value && !/^https:\/\//i.test(value)}<small
      role="alert"
    >
      Use an HTTPS URL.
    </small>{/if}
{/snippet}
<div class="fields">
  <label>Name<input required pattern=".*\S.*" bind:value={draft.name} /></label>
  <label>
    Vendor<input required pattern=".*\S.*" bind:value={draft.vendor} />
  </label>
  <label>
    Adapter<select bind:value={draft.adapter}>
      {#each Object.entries(adapters) as [value, name]}<option {value}>
          {name}
        </option>{/each}
    </select>
  </label>
  <label>
    Refresh interval (minutes)<input
      type="number"
      placeholder="Use global setting"
      min="1"
      max="65535"
      bind:value={draft.refresh_minutes}
    />
  </label>
  {#if draft.adapter === "github_releases"}<label class="span">
      <input type="checkbox" bind:checked={useRepo} />Use repository instead of
      fetch URL
    </label>{/if}
  {#if repository}
    <label>
      Repository<input
        name="repo"
        required
        placeholder="owner/repo"
        bind:value={draft.repo}
      />{@render feedback("repo")}
    </label>
  {:else}
    <label>
      Fetch URL<input
        name="url"
        required
        placeholder="https://"
        bind:value={draft.url}
      />
      {@render urlFeedback("url", draft.url)}
    </label>
  {/if}
  <label>
    Official page<input
      name="official_web_url"
      required
      placeholder="https://"
      bind:value={draft.official_web_url}
    />
    {@render urlFeedback("official_web_url", draft.official_web_url)}
  </label>
  {#if html}
    <strong class="span">HTML selectors</strong>
    {#each ["entry", "title", "body", "split_heading", "date", "link", "version"] as key}
      <label>
        {key}<input
          name={key}
          required={key === "entry" ||
            key === "title" ||
            (key === "body" && !selectors.split_heading?.trim())}
          bind:value={selectors[key as keyof typeof selectors]}
        />{@render feedback(key)}
      </label>
    {/each}
  {/if}
</div>
<details open={!!source.product_filter}>
  <summary>Product filter</summary>
  <div class="fields">
    <label>
      Include keywords (one per line)<textarea bind:value={include}></textarea>
    </label>
    <label>
      Exclude keywords (one per line)<textarea bind:value={exclude}></textarea>
    </label>
    <label>
      Heading regex<input
        name="heading_regex"
        bind:value={pattern}
      />{@render feedback("heading_regex")}
    </label>
    {#if draft.adapter === "github_releases"}<label>
        Tag regex<input
          name="tag_regex"
          bind:value={tagPattern}
        />{@render feedback("tag_regex")}
      </label>{/if}
    {#if html}<label>
        Tag selector<input
          name="tag_selector"
          bind:value={tag}
        />{@render feedback("tag_selector")}
      </label>{:else if draft.adapter === "rss_atom"}<label>
        Feed category<input
          name="feed_category"
          bind:value={category}
        />{@render feedback("feed_category")}
      </label>{/if}
  </div>
</details>
<div class="line tags">
  Categories
  {#each lib.catalog.categories as category}<label>
      <input
        type="checkbox"
        value={category.id}
        bind:group={draft.categories}
      />{category.label}
    </label>{/each}
</div>
<label>
  <input
    type="checkbox"
    aria-describedby="following-help"
    bind:checked={draft.followed}
  />Following
</label>
<small id="following-help" class="help">
  Shown in All releases, unread counts and automatic checks. Unfollowed sources
  keep their saved releases.
</small>
