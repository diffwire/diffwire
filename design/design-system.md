# Diffwire • Desktop design

Open mockups/index.html offline and use the footer selector for 13 scenes. Ctrl+K opens Commands and Esc returns to Dark. The selector replaces part of the production shortcut strip. Versions, notes, marks and publisher classifications are fictional examples. Screens are static.

This is the design the app was built from. Some of it isn't built or has changed:

- Not built:
  - The layouts below 960 px (the Sheet, and list to reader with Back). The window can't be made narrower.
  - Mute, drag handles for reordering (there are Move up and Move down buttons, and Alt+Up/Down), and removable search filters.
  - Undo after marking all as read, opening the configuration folder, and importing a catalog during first run.
  - Checking again when the connection returns, a single Offline banner, Retry failed, and Edit source beside a parsing error. The feed shows one failing source with Retry and Open in browser, and the status bar counts every failing source you follow.
  - Toasts and dialog transitions. Messages appear in the status bar.
  - The feed's Filter menu (there is one Unread only button), and details moving into the reader's header on scroll.
  - The next allowed time on a disabled Retry, and returning to the same view after an update restart.
  - A list of conflicts when importing. The preview counts what is added, changed and removed.
- bits-ui is used without shadcn-svelte, and the focus ring is drawn inside most controls.
- Sources that aren't from the library show a neutral Custom badge, not an Unofficial warning, and nobody can set Official by hand (Decision 17 in [the spec](../docs/tech-stack.md)). The mirror checks are now only a policy for the library.

## Composition

Protect the reading position during sync. Repeat the same product tile and name across navigation, feed and reader. Violet marks selection and actions. A dot independently identifies unread releases. A warning triangle denotes a mirror even when healthy.

- Opaque surfaces, single 1 px seams, no window effects. Custom 50 px title bar holds app mark, unified search, check time, global Refresh and 42 px Windows minimise, maximise/restore and close buttons. Drag blank areas, double-click to maximise, right-click for system menu. Exclude controls from dragging. Preserve Snap Layouts and resize edges. Red Close hover. Reserve 30 px for bottom keyboard hints.
- At 1280 × 800 use 230 / 358 / 692 px. At 960 × 800 use 208 / 286 / 466 px. Clamp rail 18vw to 208–260 and feed 28vw to 286–400. Independent scroll, 54 px sticky headers. Below 1100 shorten search, use icon-only read toggle and 12 px navigation. Below 960 effective pixels at zoom move rail into Sheet, then use list → reader with Back below 680. Restore offsets and focus.
- 4 px rhythm, 2 px optical adjustments, 8 px gaps, 16 px row insets, 24–48 px reader gutters. Radii 4 tags, 6 controls, 8 menus, 12 dialogs. Only overlays cast shadows (0 16px 54px #00000055 over #05060AB8 dimmer).
- Bundle Inter 400/500/600/700 and JetBrains Mono 400/500, both SIL Open Font License 1.1. Include licence files. Offline study uses installed fallbacks. Size/line height in px is 12/16 metadata, 13/19 navigation and excerpts, 14/20 row titles, 15/24 prose (14/22 compact), 18/26 H2, 29/35 H1 (25/30 compact), 13/21 code. Semibold headings, regular body, mono versions and code, tabular times. Limit prose to 72ch.
- Lucide 16 px at 1.75 stroke, 14 for provenance, 20 for empty actions. Import each icon from its own file (`@lucide/svelte/icons/search`): the package root makes every test compile all 2,000 icons. Use consistent local product art or monograms at 19 px in lists and 36 px in articles.

## Semantic colours

| Variable | Dark default | Light | Use |
|---|---|---|---|
| --background | #17181C | #FFFFFF | Feed and article |
| --sidebar | #111216 | #F6F7FA | Chrome, rail, code |
| --muted | #1D1E24 | #F1F2F6 | Hover and inset |
| --border | #303137 | #DFE0E7 | Decorative seams |
| --foreground | #F3F3F6 | #1C1C26 | Primary text |
| --muted-foreground | #ABAEBC | #555969 | Secondary text |
| --primary | #B2A4FF | #5941BD | Links and focus |
| --accent | #302B47 | #EDEAFF | Selected fill |
| --warning | #FFC179 | #914600 | Mirror and blocked |
| --success | #76DABA | #006C55 | Success and strings |
| --destructive | #FF969E | #AC243D | Errors and removal |

Use full-strength primary, secondary and status inks on neutral surfaces or selection for WCAG AA normal text (minimum 4.5:1). Use background ink on solid primary. Decorative borders alone cannot identify controls. Use secondary ink for required outlines and a 2 px primary focus ring with 2 px offset. Underline inline links. Support forced colours with Highlight and CanvasText. Label icons and counts for assistive technology.

Override variables on [data-theme=light]. System follows OS. In Tailwind v4 @theme inline map --color-background to var(--background) and repeat --color-* for each row. Alias ring and accent-foreground to primary, primary-foreground to background, popover to muted, popover-foreground to foreground and input to muted-foreground. Map --radius-sm/md/lg/xl to 4/6/8/12px and --font-sans/mono to the families above. Use bg-sidebar, border-border, text-muted-foreground and data-[selected=true]:bg-accent across shadcn-svelte primitives.

## Components and interactions

**Sidebar + Collapsible** • 34 px rows and separate disclosure target. Nesting indents a row’s contents by 18 px, never its highlight, and has no guide line. Render ordered records recursively above followed products. Leave out categories without a followed source. A 1 px border from edge to edge separates the scrolling list from the buttons below it. Scrollbars are a slim thumb that stays visible, without arrows or a track. Parent counts deduplicate across tags. Hide zero and show exact totals behind 99+. Truncate names before badges. Hover or focus replaces count with a 24 px Refresh now action, preserving health. ContextMenu offers Refresh now, Mark all as read, Edit and Mute/Unfollow. Mute suppresses unread emphasis. Unfollow excludes from combined feed and polling while retaining history.

**ScrollArea feed** • One roving tab stop. Newest publication first, stable ID tie-break. About 120 px per row. Use 7 px unread dot and semibold name, regular for read. Include mark, provenance, relative date, version Badge or title, primary tag and +N for others, two plain-text lines. Selected rows retain 3 px leading stroke and accent fill after reading. Place New since last visit below arrivals since previous session. Preserve scroll anchor on insert and offer Jump to newest. Filter DropdownMenu offers All/Unread, category and source. Search cached text in scope with removable filters and result count.

**Reader** • Pin name, version, source and read toggle. When the byline scrolls away condense provenance and exact local time into the header. BadgeCheck means Official, TriangleAlert means Unofficial with mirror host and publisher shown separately. Source opens official page externally. Label mirror link separately. Render sanitised selectable GFM with nested lists, headings, details, inline code and HTTPS links. Scroll wide tables and Shiki fences locally. Include column headings, language and Copy changing to Copied for 2 seconds. Never load images. Each one is an inline **Open image** link that opens the browser: a 24 px chip with a 14 px violet image icon, the alt text in primary ink (one line, at most 36 characters wide, or “Open image” without one) and the website in secondary ink, never shortened. Chips flow with the text and wrap like words, so a row of badges stays a row. An image inside a link, such as a badge, is one chip with two links side by side: the alt text opens the link’s page, then the icon and website open the image. The tooltip gives the full address, then the full alt text. An image without an HTTPS address is a grey chip that cannot be clicked.

**Models** • Has its own Tracker heading in the sidebar, under Unread releases, because it does not filter the releases. Replaces the feed and reader. While it is open, the last check and Refresh in the title bar are about the models, and are hidden while tracking is off. Searching goes back to the releases. All, Rumoured and Released buttons, and a lab select in the 54 px bar, then one column at most 864 px wide. The lab select opens a menu like the context menus, with a check on the chosen lab. A rumour shows its rating as a four-step meter with the word beside it: Confirmed in success ink, Strong in primary, Likely in foreground, Weak in secondary. Hover or focus explains the rating in a small popup in the menu style. Evidence sits below on the sidebar colour, each item with its date and the website it links to. Released models are 34 px rows under month headings: date, tile, name, lab and tags.

Above the list, only when there is something to say: the chosen lab with its last release and usual gap, what changed since the last visit, and a timeline of the last four weeks. A day with several releases shows their number and opens a menu. Rumours never have a place on the timeline; what was said about their dates is listed below it. A dot in the margin marks a model with unseen changes, and the Models item in the sidebar counts them. A bell to watch a model shows on hover and focus, and stays while it is on. Watching joins the view buttons while something is watched.

A model's name opens its story in place of the list: rating, what was said about the date, the evidence as a dated line that ends with the release, and more from the lab. Opening it marks its changes as seen. Back, Esc or Alt+Left returns to the same place in the list.

**Read state** • Start 1.5 seconds only while the rendered note is visible in the focused window. Cancel on change, blur or modal. Mark as unread suppresses automatic reading until another note opens. Retain newly read row in Unread releases until navigation. Confirm Mark all as read with count and scope (global, category subtree or source). Include only matching releases under filters. Offer Undo for 8 seconds.

**Buttons and overlays** • Button ghost for tools, outline for secondary and tinted primary for next action. Height 30–34 px, minimum 24 px targets. Hover uses muted, press darkens fill, disabled retains legible label with reason. Tooltip after 400 ms or focus. Menus 200 px minimum, 32 px rows, shortcuts right, separate destructive group. Dialog 730 px settings or 420 px confirmation. Trap and return focus, default Cancel for removal. Toast bottom right 320 px, polite announcement for 4 seconds, pause on hover/focus. Persistent issues remain inline.

**Command** • Command inside Dialog, 536 px wide near upper centre. Focus input, group actions, categories, products and release matches. First result selected. Show scope, shortcuts and navigation help. Include Refresh all/current, Toggle theme, Mark all read, Add source and Check for app updates. Enter executes one result. Escape restores focus.

**Motion** • Hover fades 120 ms, dialogs fade and translate 4 px over 150 ms, cubic-bezier(.2,0,0,1). Spinner 1 second linear. Reduced motion removes transforms, rotation, smooth scrolling and skeleton animation. Retain Checking and count.

## Sync and recovery

Load cache immediately then check on open. Selecting a category or source filters immediately and checks never-checked or stale members. Use source override then global interval, falling back to 15 min with polling Off. GitHub sources can wait longer to stay within GitHub's request limit. Manual actions bypass freshness, except for a GitHub source checked successfully in the last 5 minutes: say “Checked less than 5 minutes ago” if nothing else was checked. Merge concurrent checks and honour 15 second per-source cooldown and server backoff. Show next eligible time on disabled Retry. Shared URLs keep separate product health. Preserve cached releases and open note in every failure state.

| State | Response |
|---|---|
| Idle | Checked 3 min ago or Never checked. Hover/focus global or source for exact date, time, zone and last success. |
| Checking | Rotate Refresh, show completed/total, spin only affected rows. Keep browsing enabled. |
| Success | Update time even if unchanged. Manual toast “3 new releases” or “Up to date”. Background success stays quiet. |
| Partial failure | “8 of 9 checked” with failed-source list, amber dot, error tooltip and Retry failed. |
| Offline | One “Offline · Showing saved notes” banner and Retry. Check on reconnect. With no cache show connection guidance. |
| Blocked | Name host and last success. Offer Retry and Open in Browser. Never silently switch to a mirror. |
| Rate limit / parsing | Show retry time or “Couldn’t read this page” and Edit source. Keep details until recovery. |
| Loading | Only without cache, reserve row and article geometry with muted skeleton bars and announce busy. |
| First run | Choose sources from seeded catalogue or Import TOML. Show follow count before applying. |
| No results / all read | Preserve query and offer Clear filters, or Show all releases in Unread releases. |

Keep app updates separate in the rail footer. Update available opens version details during background download. Show percentage when known. Offer Restart to update only after signature verification. Allow Later, restore view on restart and offer Retry on failure. Never auto-restart.

## Settings

General uses Select for polling Off / 5 / **15** / 30 / 60 min with a hint that GitHub sources may update less often, read behaviour Immediately / **After 1.5 seconds** / Manually, and theme **Dark** / Light / System. Apply immediately and reschedule polling live. Include Open configuration folder.

Sources & categories has drag handles and keyboard Move up/down. Add and Edit open forms with Cancel and Save. Categories have name, parent (prevent cycles), order and follow switch. Removal previews affected tags and reparents children without deleting sources. Sources have name, vendor, HTTPS URL, adapter, optional product filter and interval, multi-select category tags, follow switch and Official flag. Default custom sources to unofficial. Require publisher verification for Official and apply the mirror checks before enabling. Validate inline. Confirm removal by name and explain cache impact. Import TOML validates and previews additions, conflicts and removals before Apply. Export TOML saves configuration only. Persistence choice remains independent.

## Windows keyboard map

| Keys | Result |
|---|---|
| Ctrl+K / slash | Commands / focus release search |
| F6 / Shift+F6 | Cycle regions forward / back |
| Tab / Shift+Tab | Next / previous control within region or dialog |
| Up, Down, Home, End | Move within tree, list, menu or results |
| Left / Right | Collapse or parent / expand or first child |
| Enter / Space | Activate / toggle focused control |
| J / K | Open next / previous release |
| R / Shift+R | Refresh current scope / all followed sources |
| F5 / Ctrl+R | Refresh current scope |
| M / Shift+M | Toggle read / confirm Mark all as read in scope |
| O | Open official release page |
| Ctrl+F / F3 / Shift+F3 | Find in reader / next / previous match |
| Page Up / Page Down | Scroll focused pane |
| Shift+F10 | Context menu including Refresh now |
| Ctrl+, / Alt+Up or Down | Settings / reorder focused catalogue item in Settings |
| Esc | Close top overlay or clear search and restore focus |
| Alt+Space / Alt+F4 | Window menu / close |

Suppress single-letter shortcuts while editing or composing text. Allow disabling single-key shortcuts. Provide equivalent named controls. Announce scope, count, read changes and final sync summary without speaking every spinner tick.
