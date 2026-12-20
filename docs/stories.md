# Stories

Saved storylines are kept per user and theme: `<username>/<theme>/<name>.json` in the template storage, where `name` is `<base>.t2i` or `<base>.i2v` (so `alice/beach-vacation/v1.t2i.json` and `alice/beach-vacation/v1.i2v.json` are two stories of one theme). A story's id is `{ "theme", "name" }`; the kind in the name must match its `tipe`.

- `POST /story/themes` gives the caller's themes, `POST /story/templates {theme}` the stories of one theme (loaded per theme, since you mostly stay in one). A new theme exists once a story is saved in it.
- Stories saved without a theme (the old flat layout) are not listed.
