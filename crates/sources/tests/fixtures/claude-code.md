# Changelog

## 2.1.352

- Added `/tidy-shelf --by-colour` to sort a shelf and the shelves below it in one go, with books grouped by shelf. With `--label`, each shelf gets its own card
- Added a setting for quiet pages, such as `quiet__library__open_page(shelf:north*)`
- Added `shelfRedirects` setting: a reader sent to a closed shelf lands on the nearest open one, with the bookmark kept
- Added tabs to `/shelf` for each room, such as one added with `/add-room`, and `/shelf` support for rooms with several doors
