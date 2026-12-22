# Tiramisu architecture

Tiramisu fuzzy-finds configured projects and opens their tmux sessions. It creates a missing session with its configured working directory, windows, and startup commands, then switches clients inside tmux or attaches from a shell. The picker can run in a tmux popup.

## Module boundaries

| Module | Responsibility |
| --- | --- |
| `ui` | Owns the terminal, active window stack, configured event routes, and MiniJinja rendering. |
| `controls` | Owns prompt editing, fuzzy matching and selection, and transient messages. |
| `tmux` | Expands configured projects, monitors session status, and executes session actions. |
| `event` | Defines events and the shared queue. |
| `logger` | Routes logs to stderr, a file, or the UI event queue, with a level per sink. |
| `render` | Renders named control state through MiniJinja and draws the result in the terminal. |

The entry point will load TOML into module-owned configs and run one dispatch loop. Each control kind defines its own config. Keep compatibility with the original `[[session]]` syntax in mind when choosing the root TOML layout.

## Current implementation

The entry point runs a terminal showcase. It loads the bundled example TOML or a file passed as the first argument, builds the controls and router, and draws a search prompt and picker for sample sessions using MiniJinja. It dispatches terminal input directly, drains queued logs, and routes picker selections to the feed control. A live tmux worker and window switching are planned.

The queue is a bounded FIFO with one consumer. `Event::Key` carries a Crokey key combination, serialized as a readable shortcut such as `Ctrl-x`. Presses and repeats produce the same event, and releases are skipped. The other events carry item snapshots, log messages, named control outputs, or tmux actions. The picker receives session names through `Event::Populate`. Paste and resize are outside the current event model.

The `linkme` registry builds one named control from a `kind` and its inline settings. The UI owns one collection of named control instances. Each control defines typed inputs and outputs. The runtime control decodes the routed JSON input and serializes any output. Each `Control` stores its instance name and uses it as the source when emitting an `Event::Control` through `Handler`.

- The search prompt edits text by grapheme and emits `updated` or `submitted`.
- The picker accepts prompt text, session items, and selection moves. It uses Nucleo to rank and highlight matches and keeps the selected session by name when possible. It currently emits `selected` for Open or Kill.
- The feed control keeps a FIFO of log messages and checks its configured TTL on updates. The event loop will need a tick or a timed wait to expire messages while idle.

## Windows and routing

Controls have globally unique instance names. Window names appear in bindings and window actions. The main window routes input to the search prompt and picker. A New Session popup can route input to another instance of the same prompt type. Background session snapshots and logs can reach their subscribed controls while a popup is open.

Each key binding decides what a key means in its window. Enter in the main window opens the selected session. Enter in the popup submits its text as the name for `Action::New`. A window binding can push a popup or pop back to the previous window. Rust owns those window operations. The two prompts can publish the same output types while their instance names keep the routes distinct.

Keep all bindings in one table. The current router uses unscoped bindings. Window scoping is part of the planned UI layer. Each binding matches a subtree of the serialized event. Objects match recursively by the fields listed in the pattern. Arrays and scalar values match exactly. Serialized events put their fields alongside the `type` tag. Key bindings use Crokey's serialized spelling, such as `Ctrl-x`, and currently cover explicit shortcuts. Routes deliver JSON inputs to named handlers. Controls implement the handler automatically, and the showcase handles quit through its own `ui` destination. Tmux and window actions are planned. Route inputs can use literals or JSON Pointers such as `/value/text`. A pointer preserves the referenced value's type, so a session list reaches the picker as a list. The router resolves control names against the app's control collection when a binding runs. [Example router config](examples/config.toml) covers the picker workflow.

The dispatcher routes each returned event recursively before taking the next event from the queue. An edit and its picker update therefore finish in the same dispatch turn, so the next Enter uses the latest query. A per-dispatch limit stops cyclic routes. The bounded queue is the inbox for external producers such as terminal input, tmux snapshots, and logs.

## Rendering

MiniJinja receives the named control states as `controls` and the terminal dimensions as `width` and `height`. A template can call `cursor(column, row)` with zero-based screen coordinates to position the terminal cursor after drawing. The bundled template uses the prompt index as a column offset, which is approximate for wide characters. The bundled template chooses the visible picker rows and feed messages. Set `[render].template` to the MiniJinja source directly. A multiline TOML string can hold an entire screen template. The `fg` and `bg` filters accept Crossterm color names such as `cyan` and `dark_blue`. Unrecognized names resolve to white. The template engine also exposes text attribute filters such as `bold`, `dim`, `italic`, `underline`, `reverse`, and `crossed_out`. Combine them with color filters, for example `{{ name | fg('cyan') | bold }}`. Rust clips text to the viewport while preserving color and text attribute sequences, strips other terminal control characters, and restores the terminal when the showcase exits.

[MiniJinja template API](https://docs.rs/minijinja/latest/minijinja/struct.Environment.html#method.add_template)

## Tmux and session updates

`tmux::Config` owns the session definitions. Expand roots, environment variables, and glob captures at startup. Compare configured projects with live sessions to show stopped, running, or attached status. Configured projects remain available when no tmux server is running.

Start with a session snapshot at launch. Poll about once a second in a worker with at most one listing in flight, and publish changes to the dispatcher. Refresh after local shutdown actions and check live state before acting on a selection. Restore the terminal before switching or attaching. Ctrl-X can retain the original behavior of stopping an unattached session with its configured shutdown keys.

If polling proves too slow or costly, a tmux control-mode client can trigger the same snapshot refresh. `%sessions-changed` signals session creation and destruction. A disconnected control client can fall back to polling.

[tmux control mode and notifications](https://man.openbsd.org/tmux#CONTROL_MODE)
