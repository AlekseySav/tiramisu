# Tiramisu architecture

Tiramisu fuzzy-finds configured projects and opens their tmux sessions. Enter creates a missing session with its configured windows and startup commands, then switches or attaches. The picker can run inside a tmux popup or from a shell.

## Modules

| Module | Responsibility |
| --- | --- |
| `ui` | Owns the terminal, reads input, and renders the picker using MiniJinja. |
| `ui::picker` | Owns the query, fuzzy matching, selection, and key bindings. |
| `tmux` | Expands configured projects, lists live sessions, and creates, opens, or stops sessions. |

The entry point loads TOML into a small root struct containing `tmux::Config` and `ui::Config`. The latter contains `ui::picker::Config` if the picker has settings of its own. Each module defines and validates its own settings. The entry point handles `--config` and coordinates the UI and tmux actions. Keep support for the existing `[[session]]` syntax in mind when choosing the root TOML layout.

## UI and templates

The picker takes a list of concrete rows and turns keys into actions such as open, stop, and quit. Rust handles prompt editing, fuzzy ranking, scrolling, selection, and terminal dimensions. On redraw it passes a concrete serializable view to a single MiniJinja screen template. The view includes the query, visible results, match segments, selection, session status, and counts. The template controls the screen layout and how those values are displayed.

Load the template once. Bundle a default and let `ui::Config` point to an override. The template renders terminal text. Rust clips output to the viewport, draws it, and restores terminal state on exit or error. Start with a visible prompt caret in the template so custom layouts can position the prompt freely. Escape terminal control characters in displayed data before drawing.

[MiniJinja template API](https://docs.rs/minijinja/latest/minijinja/struct.Environment.html#method.add_template)

## Tmux and session updates

`tmux::Config` owns the session definitions. Expand roots, environment variables, and glob captures once at startup. Query live sessions separately, then match them to configured projects by name to show stopped, running, or attached status. Use the same tmux server for listing and actions. With no server running, configured projects still appear as stopped and can be created on selection.

Start with a snapshot at launch and poll about once a second while the picker is open. Run the listing off the input loop so a slow tmux command cannot stall typing. Keep at most one listing in flight and redraw when its result changes. Preserve the query and selected project across refreshes. Refresh after local stop actions and recheck live state before acting on a selection. Restore the terminal before switching or attaching.

If polling proves too slow or costly, use a control-mode client to trigger the same snapshot refresh. tmux sends `%sessions-changed` when a session is created or destroyed. Rename and client changes also matter when the UI displays names and attachment status. Treat notifications as a reason to fetch a fresh list. If the control client exits or cannot attach because the server is absent, fall back to polling. Server hooks would also need a way to deliver events to the picker and clean up their registration, so polling is the smaller starting point.

[tmux control mode and notifications](https://man.openbsd.org/tmux#CONTROL_MODE)

## Existing actions

- Up and Down or Ctrl-P and Ctrl-N move the selection. Enter opens it. Esc and Ctrl-C quit.
- Ctrl-X stops a running, unattached session using configured shutdown keys or by closing its windows. The picker stays open and refreshes.
- Help, transient messages, and `--logs` can be added independently of the search and open flow.
