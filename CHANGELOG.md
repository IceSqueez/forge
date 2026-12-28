# Changelog
All notable changes to this project will be documented in this file.

## [0.7.10] - 2026-12-28
### ⚠️ BREAKING CHANGES
- **chat**: ChatPlatform send methods return ChatSendOutcome
- **integrations**: integration declarations replace disclaimer with notices and sign-in texts, and rename tile_tint to accent
- **chat**: ChatPayload, ChatSendAttempt and ChatLimits gain required fields; transcript attempts take an origin
- **sign-in**: PollCadence moved from the Twitch crate to platform core
- **chat**: AUTHOR_IS_CONNECTED_BOT_FIELD is removed from forge-types
- **sign-in**: chat-platform sign-in routes declare their grant and device-code sign-ins supply their end texts
- **integrations**: the donation setup contract is replaced by IntegrationSetup

### 🎨 Styling
- *(kick)* Drop doc comments from the realtime settings source

### 🐛 Bug Fixes
- *(kick)* Connect chat with the key Kick hands out (closes #221)
- *(net)* Accept only ASCII in header values, as the http parser does
- *(ci)* Pin actions to SHAs and scope build job tokens (closes #239)
- *(ci)* Pin and checksum-verify appimagetool (closes #231)
- *(auth)* Ignore OAuth callbacks with a mismatched state (closes #234)
- *(twitch)* Validate EventSub keepalive and reconnect URL (closes #245)
- *(server)* Require the bearer token for reads by default (closes #233)
- *(net)* Refuse redirects to plain HTTP or local hosts (closes #242)
- *(actions)* Escape chat values in HTTP step bodies (closes #240)
- *(actions)* Percent-encode chat values placed in URLs (closes #241)
- *(discord)* Attach files only from the files folder (closes #229)
- *(discord)* Stop relayed text from pinging by default (closes #238)
- *(transfer)* Flag every sensitive step in pack review (closes #227)
- *(backup)* Sweep restore staging no marker names (closes #232)
- *(storage)* Make data folder, database and logs private (closes #235)
- *(tts)* Skip Piper voices with an absurd speaker count (closes #243)
- *(audio)* Stop decoding clips past a maximum length (closes #230)
- *(soundboard)* Use only local paths for clip sources (closes #244)
- *(actions)* Refuse unsafe URL hosts and dot segments from values
- *(transfer)* Disclose what a setup import runs (closes #228)
- *(auth)* Open only https device-code sign-in links (closes #237)
- *(actions)* Treat chat lines Forge sent as unprivileged (closes #226)
- *(actions)* Match Forge echoes by message id, keep unconfirmed sends
- *(actions)* Keep unsettled Forge sends open and gate likely echoes
- *(actions)* Retire Kick bot echoes and bound broadcaster demotion
- *(actions)* Keep echo guards through late echoes and other bots
- *(actions)* Start the echo window when a queued send leaves
- *(actions)* Expire stale in-flight sends and settle routed attempts
- *(youtube)* Refund chat quota when a poll is cancelled mid-request
- *(triggers)* Give the trigger evaluator the runtime's engine tunables
- *(youtube)* Report every ban with an unknown restriction term
- *(kick)* Report every ban with an unknown restriction term
- *(audience)* Categorise events only by triggers that would fire
- *(youtube)* Pause chat receive for the local limiter's own wait
- *(youtube)* Keep local limiter refusals out of chat health and quota
- *(diagnostics)* Strip the crash hook frames from crash backtraces
- *(kick)* Report a chat send the platform did not deliver as failed
- *(youtube)* Classify each chat send where the request is made
- *(twitch)* Classify each chat send where the request is made
- *(twitch)* Log the client-id prefix when device sign-in starts
- *(donations)* Report the poll interval in effect while the poller is idle
- *(obs)* Keep the live client until the saved credential is in hand
- *(integrations)* Fall back to the default for a non-toggle live value
- *(integrations)* Highlight the setup field the service rejected
- *(discord)* Post the webhook test message in the UI language
- *(discord)* Keep webhook list usable when a stored entry is unreadable
- *(discord)* Fit the detail page to a webhook-only integration
- *(deps)* Update zbus to 6.9 for the D-Bus header advisory
- *(twitch)* Follow streamer sign-in and sign-out in the bot roles
- *(twitch)* Re-check bot moderator status when the streamer changes
- *(integrations)* Key role operation buttons by role and operation
- *(chat)* Keep the bot sender choice across chat navigation
- *(vtube)* Open connection settings without signing out
- *(integrations)* Offer Connect and name only real controls offline
- *(obs)* Let a disconnected OBS forget its saved password
- *(vtube)* Let a disconnected VTube forget its plugin token
- *(integrations)* Make detail header actions keyboard reachable
- *(i18n)* Tell Reconnect apart from Connect in Ukrainian
- *(vtube)* Keep the saved endpoint when the plugin token is rejected
- *(integrations)* Rebuild the detail once its client is retired
- *(integrations)* Keep the detail until sign-out reports its outcome
- *(youtube)* Wake the quota reset as soon as the latch releases

### 📚 Documentation
- *(readme)* State the pinned Rust 1.100.1 toolchain

### 🚀 Features
- *(storage)* Keep the last known realtime connection per platform
- *(update)* Show download progress in Settings and requested updates
- *(tts)* Add replay last and refresh voices controls
- *(events)* Carry event severity through publish, storage and replay
- *(events)* Declare event roles and neutral restriction changes
- *(kick)* Declare chat and restriction roles with ban details
- *(youtube)* Declare chat and ban roles with neutral restriction terms
- *(twitch)* Declare event severity and roles with restriction detail
- *(events)* Mark failed core runs, scripts and sends as failures
- *(discord)* Mark failed webhook events with failure severity
- *(hotkey)* Mark a failed hotkey enable as a failure event
- *(obs)* Declare severity for auth failure and scene change events
- *(soundboard)* Declare failed playback events as failures
- *(speak)* Declare failure severity for failed speech
- *(chat)* Add the chat send outcome and its event transcription
- *(chat)* Show unconfirmed sends as a may-have-been-sent warning
- *(chat)* [**breaking**] Add author class, receive health and send origin facts
- *(discord)* Reject duplicate webhook names with a Discord-owned text
- *(obs)* Produce connect and probe failure text from OBS errors
- *(twitch)* Classify chat authors by account, report receive health
- *(youtube)* Classify chat authors by channel, report receive health
- *(kick)* Classify chat authors by account, report receive health
- *(twitch)* Declare sign-in texts and own sign-in failure text
- *(youtube)* Declare sign-in texts and the consent notice with links
- *(kick)* Declare sign-in texts and the sign-in transport notice
- *(chat)* Judge own echoes by account, send state and receive health
- *(sign-in)* [**breaking**] Add a device-code port and keyed pre-connection ports
- *(obs)* Drive OBS connection setup through the setup contract
- *(vtube)* Drive VTube connection setup through the setup contract
- *(integrations)* Declare setup guide, facts and target texts
- *(obs)* Declare setup guide, subtitle and live setting markers
- *(vtube)* Declare setup guide, plugin fact, hint and flag markers
- *(donations)* Declare Donatello setup subtitle and poll interval hint
- *(donations)* Declare monobank setup subtitle and jar choice texts
- *(integrations)* Render every integration setup on one page
- *(integrations)* Declare collection operations, secrets and links
- *(discord)* Manage webhooks through the shared collection contract
- *(discord)* Open the webhook collection from a quick action
- *(integrations)* Manage Discord webhooks in the collection view
- *(integrations)* Add account roles contract for secondary sign-ins
- *(twitch)* Expose the bot account through the account roles contract
- *(integrations)* Replace the bot section with a generic roles view

### 🚜 Refactor
- *(net)* Narrow gateway internals to crate visibility
- *(emotes)* Narrow emote catalog internals to crate visibility
- *(platform)* Drop unused re-exports and narrow shared internals
- *(twitch)* Drop dead bot account lookup and narrow visibility
- *(youtube)* Trim the stream list proto to fields chat reads
- *(kick)* Drop unused poller auth export and narrow visibility
- *(donations)* Drop unused polling flags and narrow visibility
- *(desktop)* Narrow visibility and drop unused derives and keys
- *(obs)* Drop unused probe version and narrow visibility
- *(vtube)* Narrow client internals to crate visibility
- *(hotkey)* Drop unused backend tier and narrow visibility
- *(midi)* Narrow vocabulary to crate visibility
- *(discord)* Drop unused embed re-exports and narrow visibility
- *(soundboard)* Drop unused clip toggle export, narrow visibility
- *(tts)* Narrow speak queue and engine internals to the crate
- *(components)* Drop unused overlay positions and builder setters
- *(actions)* Stop computing summary fields nobody reads
- *(registry)* Drop unused field keys and narrow visibility
- *(types)* Drop unused type mismatch error and narrow exports
- *(script)* Narrow the HTTP bridge to crate visibility
- *(paths)* Drop unused folder helpers and narrow constants
- *(storage)* Drop unused settings row helpers and narrow modules
- *(server)* Drop unused rematerialization error, narrow visibility
- *(transfer)* Drop unread bundle fields and narrow visibility
- *(update)* Drop unused database unit accessors and narrow exports
- *(overlay)* Drop unread runtime asset field and narrow visibility
- *(host)* Move stop handles instead of keeping unread copies
- *(awake)* Narrow the awake service internals
- *(tts)* Drop the SSML input path no step could produce
- *(triggers)* Drop the actor declarations nothing reads
- *(storage)* Drop the viewer greeting flag and unused globals stats
- *(runtime)* Give event bus, chain and scripts one constructor
- *(platform)* Move timings into each platform's single constructor
- *(integrations)* Give each client one config-driven constructor
- *(storage)* Unify test-support features and share one set of fakes
- *(youtube)* Drop the dead polling loop and builder setters
- *(cleanup)* Drop unread fields and gate the overlay CSS guard
- *(storage)* Keep only the repo methods production calls
- *(runtime)* Split the crate-wide error by owning domain
- *(desktop)* Split the app folder into a platform base and shell
- *(runtime)* File delivery classification under the event bus
- *(runtime)* Move event-name key and datetime input to the engine
- *(desktop)* Move form and integration-name vocabulary into shared
- *(runtime)* Move task-group ownership into the event flow tier
- *(desktop)* Let each owner present its own failures
- *(runtime)* Redistribute the services folder to its owners
- *(settings)* Assemble the settings roster in the shell
- *(runtime)* Move the overlay-send step into overlay delivery
- *(runtime)* Divide the core message catalog among its producers
- *(runtime)* Drop catalog messages no producer emits
- *(desktop)* Gather the cross-screen kits into their own folders
- *(runtime)* Divide tunables and setting declarations among owners
- *(automation)* Move shared display vocabulary into the kits
- *(desktop)* Route transfer flows through the shell
- *(diagnostics)* Give diagnostics its own gpui-free folder
- *(desktop)* Read runtime events in each screen that consumes them
- *(chat)* Read bot presence in platform-neutral terms
- *(audience)* Classify feed and ban events from raw envelopes
- *(audience)* Take reply step and stream health from neutral seams
- *(bus)* Move the event bus into its own crate
- *(audience)* Move audience state into its own crate
- *(lifecycle)* Move integration lifecycle into its own crate
- *(engine)* Move donation option key and script input failure down
- *(engine)* Extract the action engine into its own crate
- *(i18n)* Give each message producer its own core catalog
- *(engine)* Keep the storage and condition failure codes private
- *(speech)* Move speech dispatch and speak steps into own crate
- *(overlays)* Move overlay delivery into its own crate
- *(steps)* Move the built-in step library into its own crate
- *(steps)* Merge the step library errors into one crate error
- *(runtime)* Cut module cycles in the engine and overlay delivery
- *(workspace)* Name re-exported items from their owning crates
- *(diagnostics)* Move diagnostics into its own gpui-free crate
- *(ui)* Move the UI base into its own crate
- *(ui)* Move binding capture into its own crate
- *(ui)* Move integration presence into its own crate
- *(ui)* Move the form kit into its own crate
- *(server)* Move the server console into its own crate
- *(ui)* Move the run kit into its own crate
- *(automation)* Move scripts, globals and queues into a crate
- *(scripting)* Move the script catalog into the engine
- *(maintenance)* Move backup, restore and update into a crate
- *(registry)* Own the branch chain keys beside the flow step kinds
- *(engine)* Declare the HTTP local-egress setting in the engine
- *(audio)* Move the TTS and soundboard screens into a crate
- *(triggers)* Move triggers, hotkey and MIDI screens to own crate
- *(tts-cloud)* Register cloud engines from their factories
- *(actions)* Move the actions screen into its own crate
- *(audience)* Move chat, home and event feed screens into a crate
- *(overlays)* Move the overlay designer into its own crate
- *(integrations)* Move the integration screens into a crate
- *(settings)* Move the settings screen into its own crate
- *(test-run)* Split the test run modal by responsibility
- *(speak)* Move the voice gate owner into the speak queue
- *(audience)* Resolve event relay owners through the catalog
- *(audio)* Give the receiver one owner in the routing service
- *(host)* Expose the host API from its crate root only
- *(tts)* Replace SpeechText with a plain String
- *(audio)* Keep the audio router internals crate-private
- *(update)* Give the process exit codes one owner
- *(chat)* [**breaking**] Forward the platform send outcome through the router
- *(integrations)* [**breaking**] Declare notices, sign-in texts and accent
- *(vtube)* Own connect, probe and approval failure text
- *(integrations)* Read sign-in and detail notices from declaration
- *(twitch)* Own the device-code sign-in port
- *(chat)* [**breaking**] Drop the unread connected-bot payload field
- *(sign-in)* [**breaking**] Open sign-in and hub failures through keyed ports
- *(timer)* Count chat lines by the reported author class
- *(integrations)* [**breaking**] Absorb donation setup into one setup contract
- *(integrations)* Drop unused live setting conversion
- *(overlay-delivery)* Drop test-only pending show count
- *(overlay-editor)* Drop unused delivery failure test hook
- *(audio-screens)* Drop unused filter failure test hook
- *(server)* Drop test-only accessors and constructors
- *(types)* Require sized values in live slot
- *(discord)* Remove the duplicate test webhook quick action
- *(midi)* Drop the device content section the detail never shows
- *(hotkey)* Drop the hotkey content section the detail never shows
- *(integrations)* Drop detail vocabulary nothing produces
- *(integrations)* Let install seeds create their own client sinks
- *(chat-send)* Drop acting-sender insert helper nothing calls
- *(reconnect)* Drop redial phase query only tests used
- *(bus)* Drop lane lookup only tests used
- *(midi)* Drop output port getter only tests used
- *(engine)* Drop sequential chain entry only tests used
- *(audience)* Drop chat view helpers only tests used
- *(ui)* Compile overlay and trigger test support only in tests
- *(overlay)* Share content schema lookup with the actions screen
- *(reconnect)* Drop write-only redial phase state
- *(vtube)* Drop supervision task hooks only tests used
- *(midi)* Drop test-only client constructor
- *(bus)* Drop loss report getter the loss watch already serves
- *(engine)* Drop test-support gated leaf executor and feature
- *(vtube)* Drop test-only client constructors and probes
- *(emotes)* Take refresh and retry cadence from the caller
- *(update)* Run startup retries on the supervisor clock
- *(soundboard)* Pass claim time into pad play claims
- *(host)* Narrow audio routing and adapter visibility
- *(integrations)* Give the enabled-connection tally one owner
- *(hotkey)* Drop test-only client constructor
- *(obs)* Drop test-only client constructor and reconnect probe
- *(kick)* Drop test-only viewer source constructor
- *(twitch)* Drop test-only bundle constructor
- *(twitch)* Drop test-only tier and chat session watches
- *(twitch)* Drop test-only credential store and seed via repo

### 🛠️ Build
- *(deps)* Bump windows from 0.62.2 to 0.101.0 (#213)
- *(deps)* Bump http from 1.5.0 to 1.6.0 (#214)
- *(deps)* Bump sha2 from 0.11.1 to 0.11.3 (#215)
- *(deps)* Bump sysinfo from 0.40.4 to 0.40.5 (#216)
- *(deps)* Bump bytes from 1.12.1 to 1.12.2 (#217)
- *(deps)* Bump taiki-e/install-action from 2.90.11 to 2.91.4 (#219)
- *(deps)* Bump parse5 (#223)
- *(profile)* Build dev profiles without debug info or incremental state
- *(deps)* Update locked crates to their latest compatible releases
- *(deps)* Resolve the lockfile against the committed manifest
- *(ui)* Take gpui 0.3.0 from crates.io on Rust 1.100.1 (closes #224)
- *(deps)* Move to jiff 1 and bump tokio, rhai, global-hotkey, zbus
- *(toolchain)* Require Rust 1.100 to match the pinned toolchain
- *(deps)* Sync the emulator lockfile with forge-registry
- *(deps)* Bump actions-rust-lang/setup-rust-toolchain (#247)
- *(deps)* Bump taiki-e/install-action from 2.91.4 to 2.91.5 (#246)
- *(deps)* Scope test-only and macOS-only dependencies
- *(deps)* Keep conformance test-only dependencies out of its library
- *(desktop)* Allow the macOS linker note on oversized unwind tables
- Inline trivial generics in dev builds to fit macOS unwind tables
- *(test)* Run tests under nextest with a 60-second limit per test
- *(deps)* Drop unused dev-dependencies from platform crates
- *(tts)* Drop cloud provider feature gates every build enables
- *(deps)* Drop unused dev-dependencies from storage and server
- *(test)* Give cold-cache Windows builds room to finish
- *(deps)* Drop the time dependency vtube no longer uses
- *(deps)* Sync the emulator lockfile with the vtube dependency drop
- Return dev builds to opt-level 0 and allow the macOS linker note
- *(cache)* Give lint its own cache key apart from the test builds
- *(cache)* Fill test caches from a separate non-cancelled workflow
- *(manual)* Run tests through nextest and keep the build timings
- *(audit)* Keep one advisory database cache instead of one per run
- *(cache)* Key build caches on the workspace build profile
- *(conformance)* Name the runtime only for the conformance tests
- *(runtime)* Keep audience state as a test-only dependency
- *(deps)* Ban tier-crossing dependencies on UI-tier crates
- *(desktop)* Drop the unused step library dependency
- *(maintenance)* Enable the diagnostics test fixtures for its tests
- *(speech)* Enable the registry test fixtures for step tests
- *(deps)* Keep the step library out of every UI crate
- *(emulator)* Keep the emulator dev build lean like the workspace
- *(lint)* Run clippy on every OS and deny warnings in release builds
- *(release)* Remap absolute build paths in release binaries
- *(audit)* Ignore the zbus 5 advisory pinned by the gpui linux stack
- *(layering)* Ban integration clients from the integrations UI
- *(layering)* Drop soundboard from storage backend wrappers
- *(test)* Finish every platform test job when one fails
- *(release)* Strip toolchain source paths from built binaries

### 🧪 Testing
- *(kick)* Cover the realtime chat settings source and rejection loop
- *(emulator)* Serve the Kick realtime connection endpoint
- *(net)* Expect a non-ASCII byte to make a header value invalid
- *(ui)* Follow the gpui 0.3 keymap API and cover recorded chords
- *(donations)* Expect a non-ASCII token to be rejected as malformed
- *(backup)* Wait for the staging discard to finish before dropping the runtime
- *(auth)* Cover OAuth callbacks that must not end the wait
- *(twitch)* Cover EventSub keepalive range and reconnect URL trust
- *(server)* Follow token-gated reads by default
- *(auth)* Cover https-only device-code sign-in links
- *(transfer)* Cover what a setup import discloses it runs
- *(chat)* Cover send attempt and failure events on direct sends
- *(net)* Cover redirect refusals into local hosts and plain HTTP
- *(actions)* Cover encoding of chat values in HTTP bodies and URLs
- *(discord)* Cover files-folder sandbox and default-off pings
- *(actions)* Cover the shared files-folder sandbox
- *(transfer)* Cover sensitive steps flagged in pack review
- *(backup)* Cover the restore staging sweep
- *(storage)* Cover owner-only data folder, database and logs
- *(tts)* Cover the Piper speaker count limit
- *(audio)* Cover clip length cap and local-only clip sources
- *(chat)* Match echoes across Kick emote markup
- *(chat)* Cover delivery classes, sent message ids and send order
- *(storage)* Read file modes without panicking helpers
- *(chat)* Cover Forge echo verdicts, grace and permission demotion
- *(chat)* Cover pre-send failures as not delivered on Kick and YouTube
- *(chat)* Cover send stages from queue to in-flight to settle
- *(soundboard)* Use drive-letter clip fixtures on Windows
- *(sandbox)* Isolate file sandbox fixtures per test
- *(sandbox)* Derive fixture paths from the temp dir on every platform
- *(tts)* Drop SSML input path coverage
- *(update)* Cover download progress readout and toast refresh
- *(tts)* Cover replay readiness and voice catalog refresh settling
- *(triggers)* Drop checks of the removed actor declarations
- *(storage)* Drop coverage of the removed greeting flag and globals stats
- *(runtime)* Build engines through their single constructors
- *(platform)* Build platforms through their single constructors
- *(integrations)* Build clients through their single constructors
- *(storage)* Use the shared fakes and single backend constructor
- *(youtube)* Drive chat tests through the supervised receive path
- *(emulator)* Drop dead fake accessors and build tests as one binary
- *(soundboard)* Build clip fixtures from a platform-neutral path
- *(cleanup)* Follow the removed fields and variants
- *(tts)* Wait for voice listings to begin before asserting refresh
- *(storage)* Drive repos through their production batch methods
- *(desktop)* Settle only once the blocking pool and ui go idle
- *(runtime)* Follow the error split to its owning domains
- *(desktop)* Follow the platform base split to its new paths
- *(runtime)* Follow delivery classification to the event bus
- *(events)* Build events with the severity field
- *(runtime)* Follow the event-name key and datetime input moves
- *(desktop)* Follow the vocabulary moves into shared
- *(runtime)* Import the task group from the event flow tier
- *(events)* Cover severity through storage, replay and history
- *(desktop)* Convert failures through their owning presenters
- *(runtime)* Follow the services redistribution
- *(settings)* Build the settings roster from the shell
- *(runtime)* Follow the overlay-send step into overlay delivery
- *(runtime)* Follow the core message catalog split
- *(desktop)* Follow the cross-screen kits into their folders
- *(runtime)* Follow the tunables and settings split
- *(triggers)* Pin the runtime cooldown capacity in trigger evaluation
- *(runtime)* Keep the task group test next to its type
- *(automation)* Follow the display vocabulary into the kits
- *(desktop)* Follow the transfer flows routed through the shell
- *(events)* Pin role conflicts and restriction envelope reads
- *(twitch)* Pin ban restriction terms, roles and fallback severity
- *(youtube)* Pin ban restriction terms and trigger roles
- *(kick)* Pin ban restriction terms and trigger roles
- *(diagnostics)* Follow diagnostics into its own folder
- *(desktop)* Follow runtime events into the screens that read them
- *(chat)* Build bot presence from its platform-neutral entity
- *(desktop)* Guard runtime event reads in the screens that own them
- *(audience)* Compile the audience tests against raw envelopes
- *(kick)* Expect an unknown term on every ban
- *(youtube)* Expect an unknown term on every ban
- *(audience)* Classify feed and ban events through the catalog
- *(audience)* Build home stats from stream health readings
- *(audience)* Cover reply step, sender fallback and stream health
- *(bus)* Run the event bus tests from the bus crate
- *(audience)* Run the audience state tests from its own crate
- *(youtube)* Keep poller tests within the call budget on slow runners
- *(net)* Use a never-listening port for refused connections
- *(discord)* Use a never-listening port for refused connections
- *(obs)* Use a never-listening port for refused connections
- *(vtube)* Use a never-listening port for refused connections
- *(host)* Use a never-listening port for refused connections
- *(youtube)* Use a never-listening port for refused connections
- *(script)* Use a never-listening port for refused connections
- *(server)* Stop the refusal server on a non-ephemeral port
- *(lifecycle)* Run the lifecycle tests from its own crate
- *(youtube)* Pin broadcast-aware pauses and local limiter refusals
- *(engine)* Read the moved donation key and script input failure
- *(youtube)* Keep local limiter refusals out of streaks and health
- *(engine)* Run engine tests on contract doubles, not step runners
- *(engine)* Run the engine tests from its own crate
- *(i18n)* Compile catalog tests against per-producer core catalogs
- *(i18n)* Report shared-code and shared-namespace catalog conflicts
- *(i18n)* Check each core message producer against its own catalog
- *(test-support)* Share catalog coverage helpers, not path includes
- *(speech)* Run the speech dispatch tests from its own crate
- *(overlays)* Run the overlay delivery tests from its own crate
- *(steps)* Run the step library tests from its own crate
- *(steps)* Name the merged step library error
- *(test-support)* Share step fixtures, outcome readers and fixed clock
- *(steps)* Run engine-and-step integration tests from the step crate
- *(engine)* Run engine-only integration tests from the engine crate
- *(storage)* Run the archive run-revision test from the storage crate
- *(audience)* Run the first-chat ledger test from its own crate
- *(workspace)* Import re-exported items from their owning crates
- *(diagnostics)* Run the diagnostics tests from its own crate
- *(diagnostics)* Use real crash hook frames in the sample backtrace
- *(ui)* Run the UI base tests from its own crate
- *(ui)* Run the binding capture tests from its own crate
- *(ui)* Run the integration presence tests from its own crate
- *(ui)* Give each shared test helper a single home
- *(ui)* Run the form kit tests from its own crate
- *(server)* Run the server console tests from its own crate
- *(ui)* Run the run kit tests from its own crate
- *(automation)* Run scripts, globals and queues tests in their crate
- *(scripting)* Run the script catalog tests from the engine
- *(maintenance)* Run the maintenance tests from its own crate
- *(scripting)* Cover what a script run outside any action can reach
- *(scripting)* Move the script globals tests next to their crates
- *(actions)* Check overlay order without the step library
- *(audio)* Run the TTS and soundboard screen tests from their crate
- *(triggers)* Run the triggers, hotkey and MIDI tests from their crate
- *(actions)* Run the actions screen tests from its own crate
- *(audience)* Run the chat, home and event feed tests from their crate
- *(overlays)* Run the overlay designer tests from its own crate
- *(forms)* Reuse the shared runtime settle and toast helpers
- *(maintenance)* Name the import test after the dropped transfer port
- *(integrations)* Run the integration screen tests from their crate
- *(settings)* Run the settings screen tests from its own crate
- *(test-run)* Import what the split modal tests now name
- *(server)* Stop restart tests from rebinding a freed port
- *(emulator)* Prove the fake twitch shutdown by its released state
- *(audio)* Follow the receiver tests into the routing service
- *(host)* Reach the host through its root and test support
- *(host)* Hand speak and audio-router doubles to UI tests as values
- *(triggers)* Run the trigger roster and combo tests from their crates
- *(tts)* Build synthesis requests from plain strings
- *(chat)* Cover send outcome classes and their event transcription
- *(kick)* Answer chat sends with an explicit sent flag
- *(youtube)* Follow the send failure into its outcome
- *(kick)* Cover chat send outcome classes and step parity
- *(youtube)* Cover chat send outcome classes and step parity
- *(twitch)* Stage scripted helix failures like the real transport
- *(update)* Name the shared exit codes instead of copies
- *(twitch)* Cover chat send outcome classes and step parity
- *(storage)* Run the sqlite integration tests as one binary
- *(overlay)* Run the overlay integration tests as one binary
- *(speak)* Run the speak queue integration tests as one binary
- *(net)* Run the gateway integration tests as one binary
- *(registry)* Run the integration tests as one binary
- *(transfer)* Run the integration tests as one binary
- *(chat)* Read send failures through the outcome
- *(runtime)* Run the integration tests as one binary
- *(chat)* Follow the composer delivery result into three states
- *(steps)* Run the integration tests as one binary
- *(chat)* Pin the send delivery class from platform to bus
- *(conformance)* Run the integration tests as one binary
- *(chat)* Pin send notices and feed tags to the delivery class
- *(integrations)* Read the kick notice from the declaration
- *(integrations)* Pin sign-in and legal texts each integration shows
- *(chat)* Build chat lines and send attempts with the new facts
- *(discord)* List the duplicate webhook name text
- *(obs)* List the new connect failure texts
- *(vtube)* Read failures through the owned failure text
- *(integrations)* Pin notice surfaces, webhook dupes and connect texts
- *(twitch)* Expect the author class on the published chat line
- *(youtube)* Skip receive health facts when reading chat lines
- *(kick)* Pass the streamer account to chat and skip health facts
- *(twitch)* List the sign-in failure texts
- *(youtube)* List the sign-in and consent texts
- *(chat)* Pin author class, mirrored lines and receive health
- *(kick)* List the sign-in texts
- *(integrations)* Read notices by kind, drop consent module tests
- *(kick)* Pin chat author class, receive health and the pong watchdog
- *(platforms)* Pin sign-in texts, notices and bot failure texts
- *(chat)* Feed send requests and evaluators the echo model inputs
- *(sign-in)* Read the poll cadence from platform core
- *(integrations)* Pin device sign-in and hub connect failure as shown
- *(twitch)* Drop the connected-bot flag test
- *(chat)* Pin own-echo verdicts by account, send state and health
- *(sign-in)* Build sign-in views and the hub from keyed ports
- *(timer)* Post chat lines with their author class
- *(sign-in)* Pin device-code port storing, cancel and boot keys
- *(donations)* Drive setup through the setup contract
- *(obs)* Open the OBS detail over setup ports
- *(integrations)* Cover setup steps, persisted interval and port lookup
- *(update)* Group tests by behaviour and parameterize cases
- *(diagnostics)* Group tests by unit and table-drive input cases
- *(awake)* Group tests by behaviour and drop handle duplicates
- *(durable)* Split atomic and private-path tests by scenario
- *(paths)* Table-drive folder layout and fold per-OS suffix tests
- *(maintenance)* Group tests by behaviour and parameterize cases
- *(settings)* Group tests by behaviour and parameterize cases
- *(update)* Split leftover machine install cases into own tests
- *(obs)* Cover OBS setup draft parsing, persistence and commit
- *(transfer)* Group tests by behaviour and parameterize cases
- *(storage)* Table-drive setting admission refusal reasons
- *(desktop)* Drop setup import cases now owned by transfer
- *(conformance)* Drop disabled-step review case owned by transfer
- *(speak-queue)* Group tests by behaviour and table-drive cases
- *(audio-screens)* Group tests by behaviour and parameterize cases
- *(soundboard)* Group tests by behaviour and parameterize cases
- *(audio)* Group tests by behaviour and parameterize cases
- *(tts-cloud)* Move shared retry and cool-down checks to their owners
- *(tts-core)* Group engine and registry tests by behaviour with rstest
- *(tts-pipeline)* Group tests by behaviour and parameterize cases
- *(speech-types)* Parameterize cases and test voice ref parsing
- *(speech-dispatch)* Group step tests by runner and drop duplicates
- *(tts-espeak)* Group tests by behaviour and parameterize cases
- *(tts-piper)* Group tests by behaviour and drop duplicate cases
- *(tts-sapi)* Group tests by behaviour and parameterize cases
- *(tts-avspeech)* Group tests by behaviour and parameterize cases
- *(vtube)* Cover connection setup validation, approval and cancel
- *(integrations)* Drive VTube connect form through scripted setup
- *(obs)* Pin client install when saved credential read-back fails
- *(integrations)* Build setup declarations from the contract default
- *(tts)* Check engine roster mapping with stub engine factories
- *(overlays)* Cover each overlay delivery failure message in owner
- *(desktop)* Drop cross-crate failure cases and roster-only deps
- *(host)* Drop step-crate dev dependency from boot smoke test
- *(settings)* Drop unused dev dependencies
- *(integrations)* Catalogue the setup guide messages of OBS and VTube
- *(donations)* Pin localized setup subtitle, poll hint and jar texts
- *(storage)* Group storage tests by behaviour and parameterize cases
- *(storage)* Group sqlite tests by behaviour and drop module suffix
- *(conformance)* Drop repo cases now owned by sqlite storage tests
- *(maintenance)* Drop backup key portability case owned by settings
- *(storage)* Group migration tests by behaviour and drop module suffix
- *(types)* Group tests by behaviour and parameterize cases
- *(registry)* Group tests by behaviour and own event variable reads
- *(events)* Split multi-scenario event tests into named rstest cases
- *(bus)* Split bus tests by behaviour and drop owner-crate duplicates
- *(platform)* Group shared contract tests and own retry loop cases
- *(script)* Regroup script tests by behaviour and drop duplicates
- *(obs)* Drop arg stack and reconnect cases owned by core crates
- *(vtube)* Drop arg stack and reconnect cases owned by core crates
- *(engine)* Drop donation money sample case owned by registry
- *(steps)* Drop backslash sandbox case owned by registry
- *(youtube)* Drop token refresh cases owned by shared single flight
- *(kick)* Drop token refresh cases owned by shared single flight
- *(monobank)* Drop poller retirement case owned by shared poll
- *(donatello)* Move poll loop cases to shared donation poll
- *(integrations)* Cover the shared setup page and its detail wiring
- *(integrations)* Cover rejected field mark and toggle fallback
- *(events)* Run donation origin cases that rstest silently dropped
- *(integrations)* Build collection fixtures with new contract fields
- *(discord)* Catalogue the webhook collection messages
- *(i18n)* Cover plain text lookup in message catalogs
- *(discord)* Cover webhook collection and test post language
- *(overlays)* Rename, table and dedupe the overlay kind tests
- *(overlay-editor)* Regroup designer tests by behaviour and drop dups
- *(overlay-delivery)* Own show delivery tests from the runtime suite
- *(console)* Split server console tests into one scenario each
- *(server)* Regroup suites by behaviour and drop layered duplicates
- *(discord)* Cover unreadable webhook listing and transport failure
- *(discord)* Cover unbound status, binding badge and quick actions
- *(components)* Drop locale case for removed discord message
- *(app)* Drop deleted discord failure case from failure texts
- *(integrations)* Cover collection secrets, operations and links
- *(twitch)* Catalogue the bot fallback message
- *(integrations)* Cover account roles signal change notification
- *(twitch)* Cover bot account roles port, snapshot and sign-in
- *(host)* Check account role ports are keyed at boot
- *(twitch)* Cover streamer changes in bot roles and port login tests
- *(integrations)* Add scripted account roles and device sign-in fakes
- *(integrations)* Cover the generic account roles view
- *(chat)* Drive the bot sender switch from account roles
- *(integrations)* Cover role buttons with uneven operation counts
- *(chat)* Cover the shared bot sender choice and its platform
- *(midi)* Drop tests of the removed device content section
- *(hotkey)* Drop tests of the removed recent triggers list
- *(integrations)* Show settings header action only with a setup page
- *(integrations)* Expect vtube recovery to open its settings
- *(obs)* Catalogue the setup forget messages
- *(integrations)* Cover offline Connect action and recovery hints
- *(obs)* Cover forgetting the saved password
- *(vtube)* Cover forgetting the plugin token
- *(integrations)* Cover forgetting stored setup secrets
- *(vtube)* Expect a rejected token to keep the saved endpoint
- *(platforms)* Script fresh codes, links and texts in device sign-in
- *(integrations)* Drive device sign-in screen through scripted fakes
- *(twitch)* Pin poll cadence to advertised device interval
- *(integrations)* Cover retired clients on the integration detail
- *(integrations)* Activate detail header actions from the keyboard
- *(donatello)* Regroup donation tests into behaviour modules
- *(monobank)* Regroup donation tests into behaviour modules
- *(discord)* Regroup webhook tests into behaviour modules
- *(midi)* Regroup tests by behaviour with rstest, drop duplicates
- *(hotkey)* Regroup unit tests by behaviour, drop duplicates
- *(hotkey)* Regroup integration tests by behaviour with rstest cases
- *(emulator)* Expect a revoked vtube token to keep the saved endpoint
- *(vtube)* Regroup tests into behaviour modules and case tables
- *(kick)* Regroup tests by behaviour with rstest, drop duplicates
- *(youtube)* Regroup tests by behaviour with named rstest cases
- *(obs)* Regroup unit tests into behaviour modules and rstest tables
- *(obs)* Regroup integration tests into behaviour modules
- *(net)* Regroup tests by behaviour with named rstest cases
- *(kick)* Drop gateway redaction and wait checks from channel lookup
- *(youtube)* Drop gateway cooldown re-checks from live poll tests
- *(update)* Drop gateway redaction, idle and cooldown re-tests
- *(emulator)* Regroup harness unit tests by behaviour with rstest
- *(emulator)* Regroup fake service and scenario tests by behaviour
- *(twitch)* Regroup tests, share runner and trigger tables
- *(host)* Regroup tests by behaviour with named rstest cases
- *(runtime)* Regroup tests by behaviour, drop engine and overlay dups
- *(desktop)* Group tests by behaviour with rstest, drop duplicates
- *(form-kit)* Regroup tests by behaviour with rstest, adopt clip tests
- *(audio-screens)* Drop clip message and sort tests owned by form-kit
- *(shortcuts)* Regroup binding capture tests, drop duplicates
- *(ui-base)* Regroup tests by behaviour with rstest, drop duplicates
- *(components)* Regroup tests by behaviour, drop duplicates
- *(steps)* Regroup step tests by behaviour, drop registry dups
- *(runtime)* Move step tests into steps, keep two wiring checks
- *(audience)* Regroup audience state tests by behaviour with rstest
- *(audience)* Regroup screen tests by behaviour with rstest cases
- *(emotes)* Regroup emote tests by behaviour, drop duplicate cdn check
- *(lifecycle)* Regroup lifecycle tests by behaviour with rstest cases
- *(integrations)* Regroup presence tests by behaviour with rstest
- *(integrations)* Regroup screen tests by behaviour with rstest cases
- *(engine)* Regroup tests by behaviour, move runtime gate tests in
- *(runtime)* Drop tests moved to engine
- *(actions)* Regroup tests by behaviour with rstest, drop duplicates
- *(triggers)* Regroup tests by behaviour with rstest, drop picker dups
- *(run-kit)* Regroup tests by behaviour with rstest cases
- *(automation-data)* Regroup tests by behaviour, drop store dups
- *(ui-base)* Gate server-decorated titlebar tests to linux as a module
- *(auth)* Abort cancelled refresh caller mid-rotation
- *(config-fields)* Cover multibyte text one over length bound
- *(events)* Pin platform channel capacity against raid-sized burst
- *(catalog-coverage)* Test uncatalogued codes in their owner crate
- *(chat-send)* Cover transport failure as unconfirmed
- *(triggers)* Check legacy variable twins once across platforms
- *(bus)* Cover event stamps and abandon totals across writers
- *(audience)* Drop stamp and abandon tests owned by bus
- *(ids)* Cover event id deserialize from string
- *(viewer-steps)* Cover per-platform viewer step config and identity
- *(twitch)* Own sender-fallback decode rejects, drop moved copies
- *(youtube)* Pin stored trigger kind ids, drop moved copies
- *(kick)* Drop chat send and legacy variable copies owned elsewhere
- *(vtube)* Move not-connected request check next to client
- *(run-kit)* Cover action picker loading, sorting and failure
- *(triggers)* Drop tests moved to picker, form-kit and actions
- *(form-kit)* Cover keywords, duration optionals, unknown-unit bound
- *(actions)* Cover step icons, drop form-kit owned modal tests
- *(overlay)* Cover send field order per overlay kind
- *(overlay-delivery)* Own overlay service, wiring and send step tests
- *(engine)* Own concurrency, run recording and action.done tests
- *(steps)* Drop tests moved to engine, move variant parsing test
- *(bus)* Cover event log bridge shutdown and relay lag counting
- *(audience)* Cover live viewer and stream live shutdown
- *(notifications)* Cover policy shutdown
- *(integrations)* Drop relay lag test moved to bus
- *(runtime)* Drop overlay and task tests moved to owner crates
- *(ui-base)* Own settle, failure conversion, date-names tests
- *(run-kit)* Cover engine failure presentation
- *(maintenance)* Cover update and transfer failure wording
- *(audio-screens)* Cover audio, speech, tts failure presentation
- *(server-console)* Cover server failure wording and token hiding
- *(server)* Pin overlay token out of error display
- *(overlay-designer)* Pin overlay error cause in log
- *(triggers)* Cover hotkey failure hiding backend detail
- *(automation-data)* Cover script failure detail
- *(components)* Check region clock weekday names resolve
- *(actions)* Cover step count plural copy
- *(event-feed)* Cover step count plural copy
- *(settings)* Cover row disclosure by stored class
- *(desktop)* Drop moved tests, tar/ulid and dead test-support deps
- *(reconnect)* Wait on session hooks instead of redial phase
- *(vtube)* Wait on connection state instead of redial phase
- *(bus)* Observe declared lanes through critical delivery order
- *(midi)* Drop output port getter test
- *(engine)* Drive chains through root scope in tests
- *(steps)* Run chains through the root scope child chain
- *(audience)* Drive viewer directory and composer via real paths
- *(overlay)* Cover content schema lookup by identity
- *(midi)* Build clients through the production start path
- *(vtube)* Supervise guard tests with a real client supervisor
- *(steps)* Gate chat send through a test-local executor
- *(bus)* Read consumer loss through the loss watch
- *(vtube)* Build test clients through the real connect path
- *(integrations)* Cover detail breadcrumb naming and hub navigation
- *(update)* Pin configured gateway timings on every update call
- *(globals)* Assert outcomes instead of waiting on them
- *(chat-history)* Count stuck writer rows in bus abandon total
- *(youtube)* Wake quota-reset tests by releasing the latch
- *(emotes)* Drive refresh tests with short cadence on real clock
- *(update)* Run startup retries on virtual clock
- *(soundboard)* Pass claim time explicitly in pad-claim tests
- *(twitch)* Drop yield-pump shield seed negative test
- *(overlay-delivery)* Merge integration tests into one binary
- *(engine)* Merge integration tests into one binary
- *(integrations)* Cover enabled-connection tally rule
- *(home)* Keep only stats-to-tally wiring check
- *(hotkey)* Build clients through supervised start
- *(obs)* Drive tests through real connect and observed state
- *(kick)* Feed bundle tests from real poller
- *(twitch)* Run bundle tests over live platform and helix fake
- *(bus)* Pin rehearsal marks, loss totals and batch linger cap
- *(engine)* Pin step telemetry, running action and echo windows
- *(net)* Pin throttle waits, verbatim bodies and refusal cause
- *(platform)* Pin refresh buffer and reconnect switch state
- *(registry)* Pin deferred range check and note encodings
- *(maintenance)* Compare supervisor success with its exit code
- *(emulator)* Wait on twitch status revisions instead of watches
- *(shell)* Pin detail rebuild on retirement and unavailable stillness
- *(twitch)* Store fixture credentials through the credentials repo
- *(emulator)* Seed twitch credentials through the credentials repo
- *(types)* Cover predicates, accessors and json edge cases
- *(trigger)* Pin command trace with only command target enabled

## [0.7.9] - 2026-12-03
### ⚠️ BREAKING CHANGES
- **overlays**: custom overlay pages no longer find content keys in the config object at load

### 🎨 Styling
- *(storage)* Format the event log batch insert
- *(twitch)* Format EventSub publish log calls

### 🐛 Bug Fixes
- *(overlays)* Match chat platform icons whatever case the step sends
- *(youtube)* Mark bans and deletes in chat (closes #198, closes #199)
- *(storage)* Drop phantom YouTube viewers left by moderation events (closes #201)
- *(overlays)* Stop filling blank step fields from stored overlay content
- *(overlays)* Carry stored overlay content into blank send steps
- *(overlays)* Play the panel sample in preview and label it as sample
- *(moderation)* Dedup restriction ids and derive timeout bounds
- *(chat)* Connect viewer restrictions whichever builder runs first
- *(chat)* Clear viewers left off a complete ban list over an older read
- *(overlays)* Seed every content field when wiring an overlay to an event
- *(overlays)* Show content field placeholders as examples, not sent text
- *(overlays)* Let frame and goal panel edits replace the content they show
- *(overlays)* Show every delivered chat and latest placeholder as an example
- *(chat)* Retry failed ban status reads and re-read after Twitch moderation
- *(twitch)* Keep viewer ids out of EventSub log lines
- *(youtube)* Keep channel ids out of chat receive log lines
- *(storage)* Name the event log origin column once in inserts
- *(twitch)* Keep gifter and shared chat host ids out of logs
- *(users)* Adopt viewer settings only on an unambiguous login match
- *(users)* Never resolve a YouTube viewer to another platform's settings
- *(storage)* Match provisional alias keys regardless of case
- *(users)* Refuse a same-platform name shared by two different actors
- *(youtube)* Forget remembered avatars on sign-out
- *(auth)* Queue a grant for revocation only after sign-out forgets it
- *(auth)* Keep platform data when signing in again
- *(storage)* Keep imported id-keyed voice aliases out of the age-out
- *(transfer)* Warn when a pre-restore copy cannot be scrubbed
- *(auth)* Revoke the replaced grant when signing in again
- *(auth)* Never revoke a whole Google grant when signing in again
- *(auth)* Keep a later sign-in through an interrupted sign-out erase
- *(emulator)* Attribute decoded push events to their data origin
- *(auth)* Never erase data or credentials a later sign-in stored
- *(auth)* Revoke a grant left staged by a sign-out interrupted at boot
- *(overlay)* Start the goal overlay with an empty label and a zero value (closes #208)
- *(voice)* Never adopt a name-keyed alias onto a YouTube viewer (closes #210)
- *(chat)* Read moderation status only for viewers the streamer sees
- *(chat)* Relist every banned group each time the banned view opens
- *(chat)* Drop queued restriction reads for viewers no longer on screen
- *(youtube)* Clear the quota limitation when the daily quota resets
- *(ui)* Keep screen actions and titles visible in small or zoomed windows (closes #209)
- *(ui)* Keep every screen body readable in small or zoomed windows
- *(storage)* Move bundled SQLite to 3.54 and repair run history (closes #206)

### 📚 Documentation
- *(overlays)* Explain sample content and running the linked action
- *(release)* Release v0.7.9

### 🚀 Features
- *(youtube)* Show Google error message and reason in step failures
- *(storage)* Cap platform data at 30 days and erase it by platform
- *(moderation)* Look up viewer timeout and ban status per platform
- *(ui)* Apply persisted interface zoom to the window rem at boot
- *(chat)* Track viewer timeout and ban status per platform
- *(chat)* Show timeout and ban badges on viewers
- *(overlays)* Run the linked action from the feeds list and preview strip
- *(chat)* Choose timeout or ban duration from the menu and viewer card
- *(overlays)* [**breaking**] Deliver overlay content to pages only through content frames
- *(chat)* Lift a timeout or ban from the viewer card and chat menu
- *(actions)* Explain that empty Send to Overlay content stays empty
- *(storage)* Age out platform data after 30 days in the retention sweep
- *(storage)* Key per-viewer settings by platform id, expire unmapped logins
- *(twitch)* Revoke main-account access and refresh tokens on demand
- *(youtube)* Revoke Google grant on demand at sign-out
- *(runtime)* Attribute history and event rows to their causing platform
- *(kick)* Revoke access and refresh tokens on demand at sign-out
- *(speak)* Reload voice aliases after platform data erasure
- *(tts)* Key voice aliases by viewer id and name them from the viewer row
- *(storage)* Re-key provisional viewer settings when the viewer is seen
- *(users)* Key per-viewer variables by platform and viewer id
- *(ui)* Zoom the interface with keyboard shortcuts and a settings control
- *(runtime)* Clear in-memory platform data and announce it on sign-out
- *(runtime)* Wait for buffered events to persist on demand
- *(auth)* Revoke platform grants durably and erase data on sign-out
- *(storage)* Keep platform data out of backups and age it out on restore
- *(privacy)* Clear erased platform data and show the 30-day cap
- *(auth)* Erase platform data on sign-out only where the platform requires it
- *(youtube)* Stop Data API calls while the daily quota is exhausted
- *(integrations)* Show a limitation banner with a reset countdown
- *(ui)* Add a nav rail, wrap grid and wrapping page header to the kit
- *(backup)* Seal scheduled backups to post-quantum keys
- *(backup)* Renew outdated schedule keys once (closes #205)

### 🚜 Refactor
- *(ui)* Express kit size tokens as rem-relative lengths
- *(ui)* Size kit components in rem-relative lengths
- *(overlays)* Share overlay send literals from one place
- *(actions)* Move the action test-run modal to a shared automation module
- *(overlays)* Remove the unused test fire without a sample
- *(storage)* Take the platform age-out cutoff from the sweep's clock
- *(ui)* Size automation screens in rem-relative lengths
- *(ui)* Size integration screens in rem-relative lengths
- *(ui)* Size tool screens in rem-relative lengths
- *(ui)* Size audio screens in rem-relative lengths
- *(ui)* Size audience screens in rem-relative lengths
- *(ui)* Size preference, data and shared views in rem-relative lengths
- *(moderation)* Drop the unused ban-list quota reason and add a limitation end

### 🛠️ Build
- *(deps)* Bump taiki-e/install-action from 2.90.2 to 2.90.11 (#196)
- *(deps)* Bump prost from 0.14.4 to 0.14.6 (#188)
- *(deps)* Bump sysinfo from 0.40.1 to 0.40.3 (#190)
- *(deps)* Bump rubato from 5.0.1 to 5.1.0 (#191)
- *(deps)* Bump rfd from 0.17.2 to 0.18.0 (#187)
- *(deps)* Bump global-hotkey from 0.9.0 to 0.10.0 (#189)
- *(deps)* Update url, quinn and sqlx to patched releases
- *(deps)* Bump ws (#200)
- *(build)* Give platform test jobs time to rebuild a cold cache

### 🧪 Testing
- *(overlays)* Cover chat platform case settling for the page
- *(youtube)* Cover Google error summaries in step failures and request.fail
- *(youtube)* Cover moderation-only ban and delete events and the delete step
- *(storage)* Cover the YouTube moderation phantom chat row purge
- *(ui)* Pin rem kit tokens to design px and zoom-after-density order
- *(storage)* Cover the 30-day data window and platform data erasure
- *(ui)* Resolve kit test lengths through design px after the rem sweep
- *(overlays)* Pin step-only delivery and frame and goal opening content
- *(settings)* Bound retention inputs at the 30-day cap
- *(ui)* Cover interface zoom snapping and design px round trip
- *(moderation)* Cover viewer restriction status and timeout bounds
- *(overlays)* Pin content backfill migration and import parity
- *(moderation)* Pin restriction id dedup and timeout range bounds
- *(chat)* Cover viewer restriction book, ban signals and countdown
- *(actions)* Restore test-run modal and ban-list test helpers after module move
- *(overlays)* Cover sample play, content headings and moved content fields
- *(overlays)* Fire runtime test shows through an explicit sample
- *(overlays)* Cover linked action run host and trigger pick
- *(overlays)* Pin that delivered content keys stay out of the page config
- *(chat)* Cover restriction badges, listing tickets and time-left format
- *(chat)* Cover duration picker choices and timeout clamping
- *(chat)* Cover lifting a timeout or ban
- *(actions)* Cover blank overlay content detection in the step editor
- *(overlays)* Pin which looks replace content from panel edits and how events seed content
- *(chat)* Cover ban status retry backoff, one-time notices and Twitch re-read
- *(storage)* Cover the 30-day platform data age-out per store
- *(storage)* Pin the platform age-out cutoff and sweep across every store
- *(ui)* Convert automation tree click target to design px
- *(ui)* Adapt overlay panel and tts filter tests to rem-sized layout
- *(ui)* Carry data origin in event and run context fixtures
- *(twitch)* Cover grant revocation and keep identities out of event logs
- *(youtube)* Cover grant revocation and drop channel id from started line test
- *(storage)* Pin per-viewer id keys and write-time data origin
- *(tts)* Pin viewer-id alias keys, read-back names and erasure reload
- *(kick)* Pin sign-out token revocation
- *(ui)* Pin interface zoom ladder, shortcuts and persistence
- *(storage)* Pin provisional login adoption and lowercase migration
- *(users)* Pin per-viewer key resolution and adoption before writes
- *(users)* Pin YouTube viewer keying and ambiguous-name refusal
- *(runtime)* Pin in-memory platform erasure and its erased event
- *(server)* Accept a mid-write reset when an oversized frame is refused
- *(auth)* Cover sign-out order, resume and grant revocation retries
- *(runtime)* Cover the persist barrier and forgetting remembered avatars
- *(auth)* Cover staged grants across failed and resumed sign-outs
- *(transfer)* Expect the age-out marker after a committed restore
- *(storage)* Cover platform-free exports and restore-time age-out
- *(setup)* Carry only id-keyed voice aliases in a setup
- *(privacy)* Cover clearing erased platform data across the desktop
- *(auth)* Cover signing in again without erasing platform data
- *(storage)* Cover id-keyed alias import across setup versions
- *(transfer)* Cover the age-out request for a non-UTF-8 pre-restore name
- *(auth)* Cover sign-out resume keeping a later sign-in
- *(storage)* Bound platform erasure tests by the sign-out instant
- *(auth)* Cover sign-out resume decisions and per-platform erasure
- *(auth)* Cover recovery of grants left staged by interrupted sign-outs
- *(overlay)* Cover the empty-label zero-value goal defaults
- *(voice)* Cover YouTube alias adoption and unknown-viewer saves
- *(chat)* Cover on-demand restriction reads and relisting on each open
- *(youtube)* Cover the quota latch and its status-revision bumps
- *(integrations)* Cover limitation banners and the reset countdown
- *(overlay)* Pin the content backfill defaults to the migration's own roster
- *(storage)* Pin the run-history telemetry repair to array rows only
- *(backup)* Cover post-quantum scheduled keys and classic-key restore
- *(backup)* Require a translated reason for an outdated schedule key
- *(backup)* Cover one-time renewal of outdated schedule keys
- *(integrations)* Step reset countdown tests by a Windows clock tick
- *(obs)* Wait out connect-time status queries before counting

## [0.7.8] - 2026-11-10
### 🐛 Bug Fixes
- *(emulator)* Open overlay pages at their tokenized address (closes #168)
- *(overlays)* Link a new event without a second send step to the same overlay
- *(window)* Draw window controls and resize edges with an integrated title bar
- *(window)* Keep a tiled side fixed when resizing from its corner
- *(chat)* Close the whisper draft when another viewer is selected
- *(discord)* Report a send that fails before the request as failed
- *(chat)* Seed follow statuses from every logged follow event of the last week
- *(actions)* Ask before closing a running test and report its end
- *(overlays)* Keep the action mode switch only as wide as its options (closes #181)
- *(ui)* Match picker searches against each entry's keywords
- *(triggers)* Show which platform each trigger belongs to

### 📚 Documentation
- *(release)* Release v0.7.8

### 🚀 Features
- *(automation)* Name the target overlay on a Send to Overlay step card
- *(overlays)* Wire an overlay to an event with the user's action and queue
- *(automation)* Show a step's key settings on its card (closes #167)
- *(overlays)* Let Show on event pick the action, queue and wording (closes #166)
- *(triggers)* Let a trigger kind report when a viewer followed
- *(twitch)* Report the follow moment of a follow event
- *(storage)* Keep known viewer follow statuses across restarts
- *(chat)* Remember viewer follow statuses from lookups and follow events
- *(storage)* Read logged events of given kinds since a moment
- *(chat)* Start follow status memory with the app and forget it on sign-out
- *(chat)* Show remembered follow dates and look one up only for an opened viewer
- *(actions)* Let a caller cancel and await one run of an action
- *(ui)* Show grid picker groups under section headers

### 🚜 Refactor
- *(storage)* Drop the overlay alerts queue role

### 🛠️ Build
- *(deps)* Bump taiki-e/install-action from 2.88.1 to 2.90.2 (#169)
- *(deps)* Bump h2 from 0.4.19 to 0.4.20 (#170)
- *(deps)* Bump flate2 from 1.1.10 to 1.1.11 (#171)
- *(deps)* Bump jiff from 0.2.38 to 0.2.39 (#172)

### 🧪 Testing
- *(automation)* Cover the overlay name on a Send to Overlay step card
- *(emulator)* Pin overlay pages to the tokenized address and the currency amount
- *(overlays)* Follow the plan and commit wiring contract
- *(automation)* Expect the generic missing-option label
- *(storage)* Remove coverage of the dropped queue role
- *(overlays)* Cover planning and committing an event wiring
- *(automation)* Cover the declared settings shown on a step card
- *(storage)* Cover dropping queue roles and importing retired roles
- *(overlays)* Cover a second event wired into an action already feeding the overlay
- *(window)* Cover resize edges, frame corners and title bar choice
- *(window)* Cover corner resize next to a tiled side (closes #175)
- *(chat)* Cover whisper draft reset when another viewer is selected (closes #176)
- *(discord)* Cover sends refused before the request as one failed send (closes #178)
- *(twitch)* Cover the follow moment a follow event reports
- *(storage)* Cover follow knowledge storage, seeding and pruning
- *(chat)* Cover follow status memory, lookups, live follows and seeding
- *(chat)* Cover follow status flush on shutdown and erasure on sign-out
- *(actions)* Cover cancelling and awaiting a watched action run
- *(chat)* Cover the viewer card follow status over the shared follow memory (closes #177)
- *(actions)* Cover closing, stopping and background reports of a test run (closes #179)
- *(ui)* Cover picker searches through entry keywords (closes #180)
- *(triggers)* Cover platform sections in trigger pickers (closes #182)

## [0.7.7] - 2026-11-09
### ⚙️ Miscellaneous Tasks
- *(ui)* Ship the font license texts next to the bundled fonts (closes #165)

### ⚡ Performance
- *(youtube)* Track a live broadcast with one videos.list per minute (closes #157)
- *(youtube)* Widen the chat reconnect gap while chat is quiet (closes #159)
- *(youtube)* Look for a broadcast less often while offline (closes #158)

### 🐛 Bug Fixes
- *(youtube)* Keep the quota refund when the chat poller stops mid-request
- *(overlays)* Keep a card's shown content after a sample preview
- *(overlays)* Explain that overlay text is a default a step overrides (closes #161)
- *(overlays)* Keep a card's shown content after playing a sample show
- *(ui)* Set input placeholders apart from entered text (closes #162)
- *(automation)* Keep replays and test events out of cooldowns and timer counts
- *(automation)* Use sample ids and logins no real account can have
- *(automation)* Mark test and replay runs and keep them out of action stats
- *(automation)* Let steps of a test or replay run act as a rehearsal

### 📚 Documentation
- *(release)* Release v0.7.7

### 🚀 Features
- *(integrations)* Show API usage as a per-session counter (closes #160)

### 🧪 Testing
- *(integrations)* Cover per-session API call counters
- *(youtube)* Cover the broadcast check, offline wake and quiet reconnect
- *(overlays)* Cover card content returning after a sample preview
- *(overlays)* Cover the default-text hint per overlay look
- *(automation)* Cover test and replay runs as rehearsals
- *(automation)* Pin sample ids and logins no real account can have
- *(overlays)* Cover preview sends keeping a card's retained content
- *(ui)* Cover the italic face for input placeholders

## [0.7.6] - 2026-11-07
### ⚠️ BREAKING CHANGES
- **youtube**: YouTube sign-in and chat stop working in v0.7.5 and older; update to v0.7.6 or newer

### 🐛 Bug Fixes
- *(integrations)* Log unreadable current values at debug level

### 📚 Documentation
- *(release)* Release v0.7.6

### 🚀 Features
- *(youtube)* Update the earliest upcoming broadcast when none is live
- *(integrations)* Let quick action fields read their current value
- *(youtube)* Read the broadcast's current title, description, category and privacy
- *(twitch)* Read the channel's current title, category and tags
- *(kick)* Read the channel's current title and category
- *(integrations)* Prefill quick action forms with current values (closes #154)
- *(twitch)* Tell Prime subscriptions apart in subscription triggers (closes #156)

### 🛠️ Build
- *(youtube)* [**breaking**] Rotate the YouTube client secret (closes #155)

### 🧪 Testing
- *(youtube)* Cover the active-else-earliest-upcoming broadcast target
- *(integrations)* Cover quick action current-value markers and host slot
- *(youtube)* Cover reading the broadcast's current stream values
- *(twitch)* Cover reading the channel's current title, category and tags
- *(kick)* Cover reading the channel's current title and category
- *(integrations)* Cover quick action prefill from current values
- *(twitch)* Cover pairing subscriptions with their Prime chat notice

## [0.7.5] - 2026-11-06
### 📚 Documentation
- *(release)* Release v0.7.5

### 🚀 Features
- *(youtube)* Show YouTube Terms of Service and privacy policy links (closes #152)

### 🧪 Testing
- *(youtube)* Cover consent link ranges, order and policy URLs

## [0.7.4] - 2026-11-06
### 🐛 Bug Fixes
- *(actions)* Keep only the newest picker options in the step editor (closes #144)
- *(chat)* Label the channel owner's badge BROADCASTER in the chat screen
- *(overlays)* Repaint a static overlay when OBS shows its source again (closes #145)
- *(youtube)* Keep a sign-in made while the daily quota is used up (closes #149)
- *(youtube)* Lift the quota limit once the channel identity resolves elsewhere
- *(youtube)* Scope the chat transcoder dead-code expectation to non-test builds
- *(youtube)* Refresh a rejected token and honour quota and throttle waits on streamed chat
- *(youtube)* Update the quota tile as quota is spent and label it as quota (closes #150)
- *(youtube)* Log chat receive and its transport changes instead of polling (closes #151)

### 📚 Documentation
- *(release)* Release v0.7.4

### 🚀 Features
- *(chat)* Carry Twitch badge images on chat messages for overlays
- *(overlays)* Show badge images and role icons in the chat overlay (closes #146)
- *(youtube)* Add the live chat stream message types and its endpoint
- *(net)* Open server-streaming gRPC calls through the gateway
- *(youtube)* Read streamed chat pages through the existing chat mapper
- *(net)* Classify gRPC call outcomes into gateway failures
- *(youtube)* Receive live chat pages over the streamed chat call
- *(youtube)* Receive live chat over the stream with polling as the fallback (closes #148)
- *(youtube)* Show whether live chat is streamed or polled in its health row

### 🛠️ Build
- *(net)* Enable HTTP/2 in the HTTP client and keep gateway calls on HTTP/1.1

### 🧪 Testing
- *(actions)* Settle picker refetches before checking the failure toast (closes #143)
- *(actions)* Drop a stale picker fetch finishing after a newer one
- *(overlays)* Pin the repaint after a hidden static overlay is shown again
- *(chat)* Cover badge pictures from the Twitch catalog to the chat overlay
- *(emulator)* Model the Helix chat badge endpoints in the fake Twitch
- *(youtube)* Cover sign-in and channel identity resolve under a used-up quota
- *(net)* Pin the gateway TLS offer to HTTP/1.1 only
- *(youtube)* Pin streamed chat pages to the REST item shape and mapper
- *(net)* Name the protocol-not-offered failure in the variant tables
- *(net)* Cover the streamed gRPC call and its status classification
- *(youtube)* Cover streamed chat receive, its supervisor and the connect path
- *(youtube)* Cover the live chat transport mode in the supervisor and health row
- *(host)* List the YouTube streamed chat endpoint in the surface roster
- *(emulator)* Point the YouTube streamed chat endpoint at the fake so runs stay offline
- *(youtube)* Cover quota change notifications and the quota health row

## [0.7.3] - 2026-11-05
### 🐛 Bug Fixes
- *(actions)* Substitute variables inside JSON settings before parsing them (closes #140)
- *(actions)* Keep a variable after a pending JSON escape unresolved so values cannot break out of strings
- *(overlays)* Show content delivered while the page is hidden as soon as it becomes visible (closes #141)
- *(overlays)* Hide an overdue show at once when its page becomes visible
- *(tts)* Keep the viewer name typed in the set voice alias step
- *(actions)* List the set global name once among pack references

### 📚 Documentation
- *(release)* Release v0.7.3

### 🚀 Features
- *(actions)* Pick webhooks and other known resources from lists in steps (closes #142)

### 🧪 Testing
- *(actions)* Cover JSON-aware variable substitution in settings fields
- *(overlays)* Compose probe pages from each kind's page assets
- *(overlays)* Cover content delivered while the page is unseen
- *(overlays)* Time an overdue hide from before the page becomes visible
- *(actions)* Cover step pickers for webhooks, chat targets, aliases and globals
- *(tts)* Keep a typed viewer name in set alias and the alias picker in switch
- *(packs)* Classify the new step pickers as integration-owned lists

## [0.7.2] - 2026-11-04
### ⚙️ Miscellaneous Tasks
- *(deps)* Bump taiki-e/install-action from 2.87.31 to 2.88.1 (#123)
- *(deps)* Bump zbus from 6.1.0 to 6.2.0 (#125)
- *(deps)* Bump rustix from 1.1.5 to 1.1.6 (#126)
- *(deps)* Bump zeroize from 1.9.0 to 1.9.1 (#127)
- *(deps)* Bump log from 0.4.34 to 0.4.35 (#124)
- *(deps)* Bump sysinfo to 0.40 and handle fallible system queries

### 🎨 Styling
- *(automation)* Format the bulk bar button labels

### 🐛 Bug Fixes
- *(transfer)* Keep the pack import preview compact (closes #108)
- *(actions)* Name test run rows after step labels (closes #109)
- *(overlays)* Say the preview ignores custom code (closes #110)
- *(integrations)* Count every enabled external service (closes #111)
- *(discord)* Show offline until a webhook exists (closes #112)
- *(tts)* Pick alias voices from a list, sort by alphabet (closes #114)
- *(overlays)* Drop moderated messages from the chat overlay (closes #116)
- *(overlays)* Stop avatar lookups while a platform refuses them
- *(overlays)* Drop channel emotes only after their loader stops
- *(updates)* Fetch the manifest only for a newer release (closes #121)
- *(emulator)* Serve emote providers from a loopback fake
- *(media)* Delete media files once nothing uses them (closes #135)
- *(overlays)* Guard the alert card against its configured maximum size
- *(automation)* Highlight only the marked rows while a bulk selection is active
- *(overlays)* Replay retained content only to the page that just connected (closes #139)
- *(packs)* Carry media picked in action steps and library images through packs (closes #137)

### 📚 Documentation
- *(contributing)* Make issue templates plain for users (closes #115)
- *(release)* Release v0.7.2

### 🚀 Features
- *(tts)* Group voices by language and add filters (closes #113)
- *(overlays)* Set chat row count and fade-out delay (closes #117)
- *(overlays)* Hide chat commands and chosen accounts in chat overlays
- *(overlays)* Mark stream event rows in the chat overlay (closes #118)
- *(overlays)* Show viewer avatars in the chat overlay (closes #119)
- *(overlays)* Show 7TV, BTTV, FFZ and Twitch emotes (closes #120)
- *(donations)* Monobank jar progress trigger (closes #122)
- *(overlays)* Bound the alert card size and choose wrap or ellipsis (closes #129)
- *(overlays)* Split the accent into separate text and border colors (#130)
- *(overlays)* Regroup overlay settings into fixed sections (closes #130)
- *(overlays)* Add a main text color to every overlay with text (closes #131)
- *(overlays)* Treat a zero card maximum as no limit like the minimum (#129)
- *(overlays)* Add chat platform icons, row background and row width (closes #133)
- *(overlays)* Let a send step pick the image and sound for one show (closes #132)
- *(automation)* Multi-select actions and triggers with bulk enable, disable and delete (closes #136)
- *(automation)* Name bulk buttons by how many selected rows they change
- *(overlays)* Add a Card overlay that keeps an icon and text on screen (closes #134)
- *(chat)* Publish badges, name color and avatar from every chat trigger (closes #138)

### 🧪 Testing
- *(transfer)* Pin apply-to-all and grouped overlay files on import
- *(actions)* Pin test run row names
- *(integrations)* Pin the connection tally and live Discord status
- *(integrations)* Pin the status of configured integrations
- *(tts)* Pin voice filtering, grouping and listing cache
- *(tts)* Pin the alias voice list and alphabet sort
- *(overlays)* Pin chat row removal per platform and frame
- *(tts)* Run fake piper binaries one at a time to avoid busy text files
- *(overlays)* Pin chat row limit and hide-after bounds and page keys
- *(overlays)* Match withheld overlay sends in show queue tests
- *(overlays)* Pin chat overlay command and account filters
- *(overlays)* Expect the chat event field in pinned samples
- *(overlays)* Pin chat event marking, labels and event-row filtering
- *(overlays)* Pin chat avatar vetting, lookups and delivery
- *(overlays)* Pin the avatar lookup pause and its end
- *(overlays)* Expect the emote size in the chat style pin
- *(overlays)* Pin emote catalogs, precedence and message parts
- *(overlays)* Read a padded platform the same for emotes and avatars
- *(updates)* Fetch release-scoped manifests in update tests
- *(integrations)* List monobank among trigger-owning integrations
- *(donations)* Pin monobank jar progress tracking, polling and trigger
- *(overlays)* Cover alert card size bounds and text overflow
- *(overlays)* Cover the text and border color split
- *(overlays)* Cover the settings panel regroup and delivered fields
- *(overlays)* Cover the main text color across page, preview and panel
- *(overlays)* Cover zero as no card maximum and drop limit toggle tests
- *(media)* Cover collecting unreferenced media blobs and files
- *(overlays)* Cover chat platform icons, row look and per-show media
- *(automation)* Cover multi-select gestures, bulk bar and bulk enable, disable and delete
- *(overlays)* Cover connect replay reaching only the connecting page
- *(overlays)* Cover the card look, its opening content and panel edits
- *(chat)* Cover badges, name color and avatar on every chat trigger
- *(packs)* Cover step-picked media and library images through packs
- *(overlays)* Keep the symlink-only error import off Windows builds

## [0.7.1] - 2026-11-01
### 🐛 Bug Fixes
- *(ci)* Bake Kick client credentials into release builds
- *(integrations)* Give first-run connect flows their sign-in

### 🧪 Testing
- *(integrations)* Pin a ready sign-in on a first-run connect flow

## [0.7.0] - 2026-11-01
### ⚠️ BREAKING CHANGES
- **obs**: 30 OBS trigger ids and 23 OBS step ids are renamed; old ids are migrated in storage and on import, external clients naming them stop matching

### ⚙️ Miscellaneous Tasks
- *(emulator)* Sync lockfile with the discord net dependency
- *(solution)* Mark workspace crates as unpublished
- *(solution)* Drop unused dependencies
- *(emulator)* Align sha2 and base64 with the workspace
- *(emulator)* Drop the removed monobank dependency from the lockfile
- *(tts)* Remove the replaced speech crate directory
- *(tts)* Drop async-trait from the OS engine crates

### 🎨 Styling
- *(emulator)* Format the VTube seed call
- *(emulator)* Format the twitch test imports
- *(solution)* Format resolved test imports
- *(emulator)* Format the stress runner

### 🐛 Bug Fixes
- *(obs)* Send input settings as a plain JSON object and read them back
- *(i18n)* Resolve UI text on the UI thread, never on a worker
- *(tts)* Escape spoken text in SAPI SSML and release COM in order
- *(integrations)* Debounce typed option-list dependencies and hold Run
- *(vtube)* Offer hotkey, expression, model and item pickers as option lists
- *(net)* Pin screened addresses and strip headers on cross-origin redirects
- *(runtime)* Keep script bodies out of errors and read typed step inputs strictly
- *(script)* Pass arrays, objects and datetimes between scripts and values
- *(ui)* Never write settings snapshots before they finish loading
- *(ui)* Gate favorites, backup schedule, midi devices and voice strategy on load
- *(settings)* Fail loudly on undecodable stored settings and gate their edits
- *(integrations)* Sign out only after credentials are forgotten
- *(scripts)* Cascade script renames and archive deletes; find the default queue by id
- *(components)* Share one editing layer across text inputs and fix IME selection
- *(components)* Keep secure input text away from input methods
- *(tts)* Find piper on Windows, scale every output format and reap timed-out engines
- *(tts)* Keep engines alive across messages and build them off the runtime
- *(kick)* Drop late state from retired chat sessions and cancel waits
- *(youtube)* Reset long chat poll interval at the Pacific quota rollover
- *(emulator)* Detect the lost server port race from forge's current log line
- *(net)* Block site-local, 6to4-embedded and local-use NAT64 addresses
- *(net)* Make throttle cool-downs monotonic and honour limiter weight
- *(net)* Refill limiters from the cool-down deadline without a burst
- *(net)* Treat a 503 as throttling only when Retry-After is present
- *(twitch)* Send EventSub subscriptions through the Helix rate limiter
- *(twitch)* Finish sign-in through bounded OAuth and Helix gateways
- *(net)* Mask scheme tokens and refuse Authorization as an API key
- *(twitch)* Keep device sign-in polling through throttling
- *(tts)* Bound cloud catalog calls and stop them blocking queue start
- *(tts)* Sign Polly calls through the gateway and list every voice page
- *(youtube)* Route Data API calls through one shared cancellable gateway
- *(twitch)* Keep expected Helix refusals out of request.fail
- *(youtube)* Send Google OAuth through a bounded gateway with cancellable refresh
- *(kick)* Bound Kick HTTP calls on shared gateways and isolate channel info
- *(kick)* Send Kick OAuth through a bounded gateway with cancellable refresh
- *(auth)* Sign out through the credential managers' refresh guard
- *(discord)* Post webhooks through the shared gateway with strict routes
- *(donations)* Move Donatello and Monobank onto bounded gateways
- *(updates)* Fetch and stream releases through bounded gateways
- *(emulator)* Refresh lockfile after platform crates dropped reqwest
- *(egress)* Run HTTP sub-action and script HTTP on one user-directed core
- *(twitch)* Retry transient EventSub subscription failures within the session
- *(globals)* Show an object placeholder for the object kind
- *(ui)* Apply the density setting across every view
- *(ui)* Let Escape in a focused field dismiss the enclosing modal
- *(script)* Publish script global changes through the sub-action path
- *(awake)* Persist stay-awake through one ordered desktop writer
- *(emulator)* Read forge boot signals from structured fields
- *(runtime)* Fail steps on invalid choices, logins and weights instead of defaulting
- *(soundboard)* Key playback events by play id and reject non-numeric volume
- *(actions)* Label the switch step input as a value
- *(soundboard)* Clear a pad's playing row when its play is stopped before start
- *(youtube)* Emit one chat event per text and fix delete, ban, gift and tombstone fields
- *(twitch)* Expose host_id on shared chat session updates
- *(tts)* Make emote-to-word and strip-Twitch toggles exclusive
- *(chat)* Mark moderated chat rows by author id and scope deletes by platform
- *(desktop)* Key moderation marks, alias rows and list ids by stable ids
- *(actions)* Let storage append trigger link positions and order ties by id
- *(triggers)* Resolve legacy variables through their canonical twin
- *(chat)* Publish the triggering message id so reply and delete steps can target it
- *(obs)* Keep run variables after query steps and define ids, kinds and keys once
- *(vtube)* Keep run variables after lookup and item steps
- *(actions)* Decode step trees through one codec and keep malformed nested steps
- *(actions)* Edit nested chains through the step codec and keep unreadable entries in place
- *(obs)* Carry the step and trigger copy over to the renamed ids
- *(scripts)* Derive the script API catalog from the function registrations
- *(server)* Report available platforms and match viewers from registry data
- *(overlays)* Validate overlay config on every save and on pack and setup import
- *(tts)* Resolve voices in one place inside the speak queue and fix single-voice and unknown-prefix aliases
- *(tts)* Apply a shrunk repeat window to the very next message
- *(soundboard)* Keep accepting whole-number float volumes saved by older versions
- *(actions)* Treat an old switch-off flag as absent and reject blank required text after substitution
- *(twitch)* Keep the reward update toggle labels and the poll question hint in step with their copy
- *(settings)* Keep golden tsv fixtures LF on every platform
- *(i18n)* Resolve translated text from one process-wide bundle on every thread
- *(i18n)* Expect the resolver to be unused only outside test builds
- *(storage)* Rename retired kind ids in history before failure text changes shape
- *(storage)* Keep JSON key order for storage tests only so downstream builds stay unaffected
- *(youtube)* Keep the response body out of step failure details
- *(twitch)* Isolate EventSub scope rejections per topic and track subscriptions as typed records
- *(tts)* Classify engine failures from typed sources and stop retrying rejected requests
- *(awake)* Open the platform backend only on the first enable
- *(platforms)* Keep upstream bodies out of error text and show transfer failures through codes
- *(tts)* Close the defect sweep across speech engines, the queue and audio output
- *(twitch)* Close the defect sweep across chat, helix and lifecycle
- *(obs)* Close the defect sweep across OBS and VTube sessions
- *(vtube)* Drop a session whose write stalls instead of blocking shutdown
- *(platforms)* Close the defect sweep across YouTube and Kick
- *(storage)* Close the defect sweep across storage, transfer and restore
- *(server)* Close the defect sweep across server, discord, hotkey, midi and soundboard
- *(core)* Close the defect sweep across runs, cancels, scripts and file steps
- *(twitch)* Align trigger field labels and guest state options with their forms
- *(emulator)* Follow the VTube credential and sink changes
- *(pipeline)* Judge blocklist and skip rules on the spoken text
- *(ui)* Close the defect sweep across screens, boot, feeds and settings
- *(core)* Close the decided runtime, trigger, hotkey and overlay defects
- *(update)* Keep the install recoverable and guard every off-loopback bind
- *(vtube)* Bound connect and start-path writes and drive suites through timing
- *(storage)* Stop failed reads acting as defaults and sweep crashed imports
- *(ui)* Carry one failure text type and close the remaining screen defects
- *(integrations)* Close the remaining defects and script stalled VTube writes
- *(ui)* Close the low severity sweep across screens, chords and shared components
- *(solution)* Close the low severity sweep across runtime, storage and integrations
- *(hotkey)* Build the backend fallback on Windows and macOS
- *(ui)* Stop Escape leaking through popups and share the undo toast
- *(ui)* Keep the list cursor on the row a click selected
- *(ui)* Return keyboard focus to the list when a modal closes
- *(ui)* Return list keys after modals and clicks outside the list
- *(script)* Run scripts on a large stack without closures or curry
- *(ui)* Wrap confirm footer so long labels keep every button whole
- *(ui)* Scroll keyboard focus into view on Tab
- *(platform)* Report sign-in required when chat has no credentials
- *(ui)* Keep modal scrolling, tooltips and confirm cards within bounds
- *(solution)* Carry message codes instead of finished English in contracts
- *(integrations)* Resolve every option picker through its integration
- *(integrations)* Deliver the final disconnect event before retiring the relay
- *(solution)* Carry reject reasons, reject bare conditions, add test seams
- *(platform)* Redact poller warnings and surface timestamp failures
- *(ui)* Keep focus frames whole and tidy component details
- *(solution)* Send float globals as numbers and tidy storage and transfer
- *(platform)* Log credential load failures behind reconnect controls
- *(ui)* Stop slicing ids by bytes, escape data paths and move work off render
- *(ui)* Carry every icon the registries name and keep PCM16 exact
- *(ui)* Show the active segment icon and split large screen files
- *(storage)* Always bind credentials to their id and warn on bot sender
- *(solution)* Log lost failures, stop discord pings and drop dead capability code
- *(hotkey)* Store canonical combos and add test seams across crates
- *(ui)* Report silent failures, move work off render and name literals
- *(platform)* Match YouTube quota costs and close remaining integration gaps
- *(ui)* Update voice rosters live and name remaining layout constants
- *(server)* Parse wire values as plain JSON and close remaining platform rows
- *(server)* Log only the shape of rejected action arguments
- *(hotkey)* Build backend health from the tier on every platform
- *(storage)* Sync backup renames and hide raw failures from remote clients
- *(solution)* Show persistence failures and share device and queue paths
- *(solution)* Surface overlay and transfer failures and tidy polish rows
- *(solution)* Clear retired clients, type failures and bound task shutdowns
- *(storage)* Rename a global and set its value in one transaction
- *(transfer)* Restore overlay files from uncommitted imports after a crash
- *(storage)* Keep globals steps working after updating from the last release
- *(storage)* Reseal credentials from the last release at startup
- *(storage)* Carry renamed ids and fields over from the last release
- *(ui)* Keep selecting past field edges and show only forge paths in logs
- *(solution)* Build every crate alone without warnings
- *(storage)* Refuse enabling an archived trigger
- *(overlays)* Ask before removing a color in use and reset every overlay
- *(overlays)* Remove custom colors from each swatch and show true hues
- *(overlays)* Draw previews with the ink each page uses
- *(twitch)* Keep one active broadcaster identity for all account paths
- *(tts)* Cancel abandoned speech in one shared AVSpeech and SAPI worker
- *(tts)* Keep speech text alive when SAPI cannot confirm it stopped
- *(audio)* Zero the level meter when the microphone is lost
- *(audio)* Finish clips that end on a partial frame
- *(events)* Keep replay reachable by scrolling long payloads

### 📚 Documentation
- *(readme)* Correct the OBS trigger count
- *(readme)* Retake every screenshot on the current app
- *(release)* Release v0.7.0

### 🚀 Features
- *(platform)* Let integrations declare option lists for pickers
- *(integrations)* Resolve quick-action option lists through one generic path
- *(obs)* Serve scene, source and profile pickers as option lists
- *(net)* Add a shared throttle-hint parser and capped body reads
- *(net)* Add the shared HTTP gateway with typed failures and redaction
- *(net)* Carry the response excerpt on throttle failures
- *(net)* Expose the resolved host and path a request will carry
- *(net)* Let requests declare expected refusals that are not failures
- *(net)* Mask path secrets declared on a request
- *(net)* Add no-redirect and fail-fast limiter options to requests
- *(net)* Stream bounded downloads and accept trusted absolute targets
- *(net)* Let a buffered request tighten its body cap
- *(tts)* Add a Strip emoji filter toggle
- *(ui)* Scale off-scale spacing with the density setting
- *(server)* Own bearer and overlay token access on the server handle
- *(ui)* Emit structured boot and server-bind signals
- *(discord)* Publish the posted message id for later edit and delete steps
- *(obs)* [**breaking**] Rename trigger and step ids to the event kind spelling and migrate stored ids
- *(scripts)* Warn on every launch while a script still names a renamed id
- *(settings)* Declare settings as typed specs with derived classes and report undeclared keys
- *(actions)* Declare step config fields once and fail invalid configs before the step runs
- *(types)* Add a coded user-text carrier and per-producer message catalogs
- *(storage)* Stamp each stored setting with its portability and disclosure class
- *(storage)* Add an opt-in settings test-support store with seeding and fault modes
- *(i18n)* Resolve coded user text through registered message catalogs
- *(settings)* Classify exports and diagnostics by stored row class and report skipped Setup imports
- *(integrations)* Report integration start failures as typed, translated errors with a matching remedy
- *(actions)* Carry step and run failures as coded user text and render them translated
- *(integrations)* Show the known connect failure reason for OBS and VTube Studio
- *(twitch)* Report step failures as translated codes with upstream text as detail
- *(actions)* Report built-in step failures as translated codes with upstream text as detail
- *(obs)* Report step failures as translated codes with upstream text as detail
- *(kick)* Report step failures as translated codes with upstream text as detail
- *(tts)* Report speech failures as translated codes and pick spoken words by voice language
- *(youtube)* Report step failures as translated codes with upstream text as detail
- *(integrations)* Report VTube Studio and Discord step failures as translated codes
- *(actions)* Report step config problems and engine failures as translated codes
- *(integrations)* Report MIDI, soundboard and script failures as coded text
- *(integrations)* Report every health tile as codes or typed quantities
- *(triggers)* Report trigger conditions as translated codes
- *(storage)* Commit imports in one transaction and bind credentials to their id
- *(vtube)* Report each connect attempt to its own form with a bounded timeout
- *(ui)* Raise the running window, show live OBS health and running queue actions
- *(twitch)* Pick live polls, predictions and redemptions in quick actions
- *(triggers)* Unify chat command arguments across platforms
- *(tts)* Persist filter row toggles and carry the alert queue role
- *(ui)* Add durable writes and one confirm and undo pattern
- *(ui)* Close every menu on Escape and share list keyboard navigation
- *(ui)* Drive menus, ban list, hotkeys and home from the keyboard
- *(ui)* Show one load failure treatment and add keyboard activation
- *(ui)* Reach every clickable and the chat feed from the keyboard
- *(integrations)* Refresh detail pages from content and status revisions
- *(integrations)* Sign out and recover credentials through one generic path
- *(ui)* Virtualize the banned list and step sliders from the keyboard
- *(solution)* Show money in its own currency and cancel downloads on close
- *(overlays)* Add alert colors and images, closes #105, closes #106
- *(overlays)* Pick alert background like accent and place images on any side
- *(tts)* Test voices with one editable text, read as written

### 🚜 Refactor
- *(integrations)* Drop the OBS-only quick-action picker path
- *(platform)* Remove the legacy picker kind from quick actions
- *(net)* Move rate limiting and the address guard into a leaf crate
- *(twitch)* Route Helix calls through the shared gateway
- *(net)* Name HTTP statuses in forge-net and drop reqwest from platforms
- *(solution)* Enforce expect attributes, tracing output and handled results
- *(solution)* Delete dead code and narrow module visibility
- *(storage)* Drop the unused script body hash
- *(ui)* Route presentation literals through design tokens
- *(solution)* Name protocol timeouts, limits and channel sizes
- *(tts)* Move speech and PCM value types into a leaf crate
- *(credentials)* Let storage classify unrecoverable stored secrets
- *(events)* Share one event channel and subscription type
- *(soundboard)* Own the sound sub-action runners off the runtime
- *(audio)* Move playback event vocabulary into the soundboard
- *(server)* Reach the event bus through history and observer ports
- *(server)* Route desktop token access through the server handle
- *(update)* Answer update-in-flight and hide journal internals
- *(storage)* Move app paths into their own leaf crate
- *(ui)* Move run disclosure next to the diagnostic bundle
- *(ui)* Move single-screen chat and hub composites into the app
- *(ui)* Own navigation in one module with an explicit navigator
- *(twitch)* Give shared session, identity and field concepts foundation homes
- *(kick)* Group modules by official API and Pusher receive transport
- *(vtube)* Route all VTS traffic through one wire module
- *(transfer)* Layer bundle mechanics, full backup, documents and features
- *(emulator)* Group fakes, fixture and harness and share fake vocabulary
- *(overlay)* Guard overlay directory confinement in one place
- *(transfer)* State pack copy id rules per kind instead of reusing pack ids
- *(net)* Make gateway and chat poll timings configurable with today's defaults
- *(events)* Type the shared observability events and their producers
- *(twitch)* Define kinds, topics, ids and payload keys once in a vocabulary module
- *(youtube)* Define kinds, ids, payload keys and lookup results once
- *(kick)* Define kinds, ids, variables and Pusher protocol once
- *(integrations)* Define vtube, discord, hotkey and soundboard vocabularies once
- *(midi)* Build bus and monitor payloads once and type the signal kind
- *(speak)* Emit every speak outcome from one typed emitter and report clears per message
- *(server)* Drop the unused default server info constructor
- *(triggers)* Own the trigger variable vocabulary in the registry with one cached seed builder
- *(integrations)* Address health metrics by declared stable ids
- *(tts)* Read the engine class from each engine's declaration
- *(tts)* Make the pipeline config the single filter model and move the repeat window to the queue
- *(settings)* Declare script, runtime, soundboard, hotkey and server settings in their own crates
- *(obs)* Declare OBS and VTube step config fields and fail invalid configs
- *(integrations)* Declare midi, discord and soundboard step config fields and fail invalid configs
- *(actions)* Declare every runtime step's config fields once and unify the shared field types
- *(platforms)* Declare kick and youtube step config fields and publish the created reward id
- *(actions)* Keep one duration field type for every step
- *(twitch)* Declare twitch step config fields and fail invalid configs
- *(twitch)* Publish every EventSub kind through a typed payload with unchanged wire bytes
- *(desktop)* Decode runtime events once through the producers' typed payloads
- *(actions)* Read step form keys, chips and queue modes from their owners
- *(settings)* Register every owner's setting specs at the composition root
- *(soundboard)* Write soundboard settings through the soundboard crate
- *(storage)* Drop soundboard setting accessors now owned by the soundboard crate
- *(vtube)* Publish the disconnect reason as a typed value and read chat viewers through a typed profile
- *(chat)* Route chat sends in the runtime and publish whispers and command matches as typed events
- *(chat)* Drop the unused payload sender parser
- *(settings)* Read and write soundboard, hotkey and server settings through typed declarations
- *(settings)* Read script and overlay settings through typed declarations
- *(settings)* Route settings screens through typed declarations
- *(integrations)* Label health metrics by stable id and carry their values as typed text
- *(settings)* Route desktop boot and services through typed declarations
- *(settings)* Read backup and safety-copy settings through typed declarations
- *(settings)* Seal raw settings access inside storage
- *(runtime)* Reserve scheduler handles before their tasks start
- *(youtube)* Assemble the integration inside its crate
- *(desktop)* Pass audio, local speech engines and platform identities into the boot
- *(server)* Create the overlay delivery hub before the server
- *(twitch)* Assemble the integration inside its crate
- *(i18n)* Derive option labels from keys and drop English defaults from the kit
- *(secrets)* Hold every credential in one redacting secret family
- *(overlays)* Build the overlay service once with its sink and pass samples by caller
- *(platforms)* Carry integration labels as typed user text
- *(solution)* Inject timing into network clients and the server
- *(runtime)* Wire the runtime through a two-stage builder
- *(solution)* Carry typed failures and localized text to every surface
- *(runtime)* Remove late-bound cells and not-ready step failures
- *(solution)* Type OAuth client secrets and drop stale suppressions and dead items
- *(solution)* Type the remaining string error seams and shared names
- *(ui)* Split the script editor and TTS filter screens into modules
- *(ui)* Split chat, server console, integration detail and MIDI screens
- *(solution)* Inject clocks, app paths and the espeak program
- *(solution)* Narrow crate surfaces and type watch and OBS results
- *(solution)* Inject test seams and keep null repos out of production
- *(tts)* Make the speak queue the only voice registry writer
- *(runtime)* Give every background task an owner that awaits its stop
- *(solution)* Move speech and integration wiring into a gpui-free host crate
- *(solution)* Give shared integration state one writer and lock policy
- *(platform)* Share the donation poll loop, status and control
- *(solution)* Build and stop the runtime from the gpui-free host
- *(platform)* Share quick action builders and the reconnect loop
- *(ui)* Split Actions, Queues and Globals into focused modules
- *(ui)* Split trigger detail and server settings, group view state
- *(solution)* Share step telemetry, trigger defaults, PCM and token refresh
- *(solution)* Collapse each crate to one error type
- *(integrations)* Declare credential state and identity per integration
- *(solution)* Inject clocks and signals behind timing-dependent paths
- *(solution)* Tighten types, events, registry and runtime details
- *(solution)* Name protocol constants and check narrowing casts
- *(integrations)* Declare catalog groups and endpoint surfaces per crate
- *(audio)* Signal playback completion and drain the callback in blocks
- *(platform)* Narrow module surfaces and name remaining constants
- *(solution)* Remove compatibility with data from before this version
- *(solution)* Own every subsystem task and share the runtime bridge
- *(platform)* Name moderation inputs and remove repeated work
- *(ui)* Split Actions and the chat timeline into child view entities
- *(ui)* Move the chat drawer and moderation into child entities
- *(runtime)* Carry date name language on the argument stack
- *(solution)* Remove old overlay and pack formats and unify config keys
- *(ui)* Split Triggers into list, detail and create entities
- *(ui)* Split Scripts and integration detail into child entities
- *(ui)* Stop passing runtime handles to views and split long render paths
- *(ui)* Read fonts from the presentation and type option lists
- *(solution)* Share secret minting and staging, drop unused capabilities
- *(platform)* Share timestamp parsing and build quick actions by name
- *(integrations)* Name the state groups inside client objects
- *(platform)* Split the twitch session and youtube poller by concern
- *(server)* Type wire codes and route requests through one access gate
- *(solution)* Type run refusals, share bulk reads and inject paths
- *(integrations)* Declare triggers and plain runners as data tables
- *(integrations)* Regroup hotkey, vtube and obs clients around typed seams
- *(tts)* Carry speech text by kind and run pipeline stages once
- *(solution)* Split speech ports, regroup modules and sweep import leftovers
- *(ui)* Group desktop modules by domain and read the palette in render
- *(runtime)* Stamp events at creation and split the execution driver
- *(obs)* Spell one concept one way and keep built-in clip names in step
- *(storage)* Chunk retention deletes and share column lists
- *(solution)* Type step positions and finish integration boundaries
- *(solution)* Narrow crate surfaces and bulk read clip media
- *(audio)* Start every sink through one method and layer the crate

### 🛠️ Build
- *(build)* Build and test the emulator workspace on every push
- *(desktop)* Drop the unused reqwest dependency
- *(lint)* Gate reqwest clients and body reads outside forge-net
- *(lint)* Enforce unused-dependency and licence/source policy
- *(build)* Gate crate layering on audio and detector closure
- *(build)* Drop the crate layering gate
- *(build)* Follow the moved kick auth module in the http boundary check
- *(deps)* Bump rhai, zbus, sha2, arc-swap and open
- *(build)* Bump taiki-e/install-action to 2.87.31
- *(deps)* Bump emulator rustls and tokio past advisories
- *(deps)* Bump pageprobe puppeteer, undici and zod past advisories
- *(deps)* Bump emulator quinn-proto, webpki and ctutils past advisories
- *(deps)* Bump gpui to zed v1.26.2 and follow the scroll event rename
- *(audit)* Ignore unreachable crypto-bigint advisory behind age p256
- *(deps)* Refresh the emulator lockfile after the voice crate merge
- *(build)* Drop the custom HTTP client boundary script
- *(emulator)* Record the tokio-util dependency in the lockfile
- *(solution)* Drop an unused conformance dependency
- *(solution)* Drop unused conformance dependencies

### 🧪 Testing
- *(obs)* Pin exact input-settings object and reject non-object settings
- *(i18n)* Resolve UI text off worker threads and warn on bundleless lookups
- *(tts)* Pin shared SSML escaping, SAPI SSML root and error mapping
- *(integrations)* Pin option-list preselect, ticketing and dependency re-resolve
- *(integrations)* Pin debounced text-dependency re-resolve and run gating
- *(obs)* Pin option-list resolution, revision triggers and picker wiring
- *(vtube)* Pin option-list resolution, revision triggers and picker wiring
- *(runtime)* Pin body-free script errors and strict JSON config inputs
- *(script)* Pin symmetric rhai value conversion and datetime handling
- *(ui)* Pin load-gated edits and coalesced snapshot writes
- *(ui)* Pin load-gated favorites, backup schedule, midi devices and voice strategy
- *(settings)* Pin strict setting decoding and load-gated settings edits
- *(integrations)* Pin delete-first sign-out and name-keyed browser source pick
- *(scripts)* Pin queue delete reassignment, cascading rename and archive undo
- *(components)* Pin IME composition selection and edit policy across editors
- *(components)* Pin secure input hiding text and compositions from the IME
- *(tts)* Pin per-format output scaling and subprocess timeout kill and pipe exchange
- *(tts)* Pin engine reuse, invalidation and espeak subprocess timeouts
- *(kick)* Pin chat session generation gate, prompt disconnect and stop grace
- *(youtube)* Pin post-rollover quota metric
- *(net)* Repoint rate limiter test doubles to the leaf crate
- *(net)* Cover dedup and acquire retry, add a recording limiter double
- *(net)* Pin 6to4, NAT64 local-use and zero-capacity dedup
- *(net)* Pin monotonic cool-down under injected time
- *(discord)* Pin a single refill window after a stale bucket
- *(net)* Pin throttle-hint parsing and capped body reads
- *(net)* Pin gateway target, status, redirect and redaction rules
- *(net)* Pin 503 throttling to Retry-After with bucket scope
- *(twitch)* Pin Helix gateway throttling, redaction and refresh rules
- *(emulator)* Pass the Helix gateway to the Twitch chat session
- *(twitch)* Pin OAuth gateway sign-in, refresh mapping and cancellation
- *(net)* Pin scheme credential masking and API key refusal
- *(tts)* Pin cloud gateway mapping, catalog startup and list keeping
- *(net)* Pin resolved request targets
- *(youtube)* Pin shared Data API budget, quota charging and request.fail
- *(net)* Pin expected refusals across gateway, Twitch and YouTube
- *(youtube)* Pin Google OAuth gateway, single-flight refresh and lookups
- *(kick)* Pin shared gateway budget, channel-info isolation and request.fail
- *(kick)* Pin OAuth gateway, single-flight refresh and sign-in routing
- *(auth)* Pin sign-out against in-flight token refreshes
- *(discord)* Pin gateway routing, throttle scopes and webhook secrecy
- *(donations)* Pin gateway redirects, cooldowns and token masking
- *(net)* Pin streaming send caps, idle budgets and trusted-absolute rules
- *(updates)* Pin split budgets, per-file caps and download redirects
- *(twitch)* Import status codes in Helix refusal tests
- *(emulator)* Model Helix shield mode status in the fake Twitch
- *(net)* Pin user-directed egress guards, headers, budgets and truncation
- *(twitch)* Pin EventSub per-topic retry policy within the live session
- *(solution)* Replace per-module panic-lint allows with clippy test config
- *(solution)* Satisfy allow_attributes and let_underscore_must_use in tests
- *(solution)* Follow the dead-code sweep in tests
- *(tts)* Pin strip-emoji persistence, defaults and live mapping
- *(storage)* Pin the scripts body_hash drop migration
- *(ui)* Follow token and palette renames in tests
- *(ui)* Follow the density parameter in the ban list disclaimer test
- *(ui)* Install the presentation global in fixtures and pin density scaling
- *(ui)* Pin Escape dismissal from focused fields, IME and nested overlays
- *(tts)* Repoint speech type tests and pin stored voice alias JSON
- *(credentials)* Pin reauth only for undecryptable stored secrets
- *(events)* Pin shared event channel lag, close and burst delivery
- *(soundboard)* Pin sound runners, control port and unsaved volume reason
- *(soundboard)* Pin output fan-out targets
- *(server)* Pin event history and observer ports on the ws server
- *(server)* Pin bearer token and reads switch on the server handle
- *(server)* Pin desktop bearer lookup and live auth toggles
- *(update)* Pin update-in-flight detection and move flow tests in-crate
- *(script)* Pin global mutation parity between scripts and sub-actions
- *(awake)* Pin ordered stay-awake toggles and store-then-send failures
- *(ui)* Pin the boot signal console field contract
- *(storage)* Move data-dir path tests to the paths crate
- *(ui)* Re-home run disclosure tests next to the desktop module
- *(ui)* Re-home input bar tests next to the desktop chat composer
- *(ui)* Pin backup-failure toast navigation and settings sidebar parity
- *(twitch)* Repoint tests to the reorganised module layout
- *(kick)* Repoint tests to the reorganised module layout
- *(vtube)* Repoint tests to the vts module and pin event decoding
- *(transfer)* Repoint tests to the layered module layout
- *(emulator)* Repoint tests to the grouped module layout
- *(overlay)* Pin unsafe-identity precedence when reading page sources
- *(runtime)* Cover strict step choices, user logins, weights and literal grammar
- *(soundboard)* Cover per-play finish events and strict master volume
- *(soundboard)* Cover play-id ownership of progress and stopped-before-start settle
- *(youtube)* Cover the single chat event, command parsing and delete default
- *(twitch)* Bind host_id on shared chat session update
- *(tts)* Cover exclusivity of emote-to-word and strip-Twitch toggles
- *(discord)* Pin message id publishing and stack preservation in posting runners
- *(chat)* Cover id-first moderation marks and platform-scoped deletes
- *(chat)* Pin id-first author removal, platform-scoped deletes and stable row ids
- *(actions)* Cover storage-appended trigger link positions and id tie order
- *(triggers)* Pin legacy variables to the canonical twin their names describe
- *(net)* Run socket timeout tests on the real clock with held or paced stub servers
- *(net)* Rewrite paused timeout tests on injected short budgets and the real clock
- *(solution)* Pin byte goldens ahead of the typed vocabulary refactor
- *(events)* Repair suites and pin typed event payloads with goldens
- *(twitch)* Pin the EventSub subscription catalog and typed event payloads
- *(youtube)* Pin typed stream and channel lookup results and runner variable mapping
- *(chat)* Pin the triggering message id through reply and delete steps
- *(kick)* Pin the Pusher wire bytes and repoint tests at the shared vocabulary
- *(obs)* Pin that query steps keep earlier run variables and declare their outputs
- *(vtube)* Pin that lookup and item steps keep earlier run variables
- *(actions)* Pin the step-tree codec bytes, walk order and kept malformed steps
- *(actions)* Pin that nested chain edits keep unreadable entries and unknown keys
- *(obs)* Follow the renamed trigger and step ids and pin the stored-id migration
- *(i18n)* Flag locale copy that names no registered kind
- *(scripts)* Pin whole-id matching and the localized renamed-id notice
- *(kick)* Compare pusher frames as parsed json, not key order
- *(desktop)* Let worker-thread import and webhook tests finish before gpui polls
- *(emulator)* Sort the kick protocol import
- *(integrations)* Pin hotkey key compatibility and typed event payloads
- *(midi)* Pin bus payloads, signal kind names and trigger matching per kind
- *(speak)* Pin speak wire payloads, reason tokens and per-message clear order
- *(server)* Pin platform availability, active-viewer matching and account parsing
- *(scripts)* Pin the derived script API catalog and the unavailable-dependency errors
- *(settings)* Pin typed setting codecs, catalog registration and the core encoding golden
- *(emulator)* Import forge vocabulary constants and share test support
- *(tts)* Follow the voice resolver into the speak queue
- *(tts)* Restore voice resolver coverage and pin single-voice and unknown-prefix aliases
- *(overlays)* Pin overlay config validation on save and on pack and setup import
- *(triggers)* Follow the trigger variable vocabulary into the registry
- *(triggers)* Cover trigger seed coverage and registry-cached declarations
- *(integrations)* Follow health metrics onto declared stable ids
- *(tts)* Pin filter output equivalence, engine classes, emote treatment and repeat window
- *(settings)* Cover owner-declared settings, clamps and unreadable-store fallbacks
- *(actions)* Cover declared step config fields and pre-run config validation
- *(obs)* Pin declared OBS and VTube step defaults and invalid-config failures
- *(integrations)* Pin midi, discord and soundboard step defaults and invalid-config failures
- *(platforms)* Pin kick and youtube step defaults and declared-field config failures
- *(twitch)* Cover declared step fields and pin stored defaults
- *(actions)* Follow declared step config in runtime and registry tests and pin every stored default
- *(twitch)* Cover typed EventSub payloads per topic and prune subsumed tests
- *(desktop)* Cover runtime event decode, failure flags and feed categories
- *(actions)* Cover owner-read step keys, trigger-category chips and queue mode events
- *(settings)* Cover the composition-root settings catalog and soundboard setting writers
- *(types)* Cover the user-text carrier and message catalog contract
- *(i18n)* Cover the process-wide bundle across threads and the thread override
- *(chat)* Move chat-send routing tests to the runtime router and cover typed whisper, command and vtube events
- *(storage)* Cover settings row classes, migration backfill and the memory test store
- *(i18n)* Cover the user-text resolver, catalog checks and process display formats
- *(settings)* Cover stored-class exports, admission skips and setting undo
- *(solution)* Repair suites for typed start errors and coded failures, cover migration and catalogs
- *(integrations)* Cover the OBS and VTube connect failure reasons
- *(integrations)* Repair health suites and cover typed settings, metric catalogs and rendering
- *(settings)* Repair suites for typed declarations and cover stored reads, hotkey refresh and safety-copy mode
- *(twitch)* Assert step failures by code and typed args, cover failure mapping and catalog parity
- *(actions)* Assert built-in step failures by code and typed args, cover catalog parity
- *(twitch)* Drop the paused clock from tests that run real I/O
- *(obs)* Assert step failures as catalogued codes, cover variant mapping and catalog parity
- *(storage)* Prove the WAL reset from a state already past the threshold
- *(solution)* Make timing-dependent tests hold on slow runners
- *(solution)* Replace paused clocks around real I/O with injected timings
- *(overlays)* Wait for the torn-down panel's save instead of counting runtime yields
- *(settings)* Move non-desktop suites onto typed settings and the storage test store
- *(solution)* Wait for observed state instead of counting runtime yields
- *(emulator)* Format the seeded settings imports
- *(settings)* Move desktop and storage suites onto typed settings and the storage test store
- *(desktop)* Boot a full runtime with fake inputs and walk it end to end
- *(solution)* Run socket and storage suites on the real clock
- *(solution)* Tighten test checks and emulator validation and reporting
- *(runtime)* Check the url open failure text without launching anything
- *(tts)* Follow the shared wait helper in the playback start suite
- *(solution)* Cover pure helpers and the script sandbox and stop leaking temp dirs
- *(ui)* Compare rejected origins by their typed error
- *(solution)* Wait on signals, share fixtures and cover remaining test gaps
- *(discord)* Take the worker baseline before the client boots
- *(actions)* Cover refused step undo and pending writes off screen
- *(ui)* Cover list keyboard order, filtering and rename silence
- *(ui)* Cover list cursor after clicks, hidden rows and open menus
- *(transfer)* Run import jobs on a worker free of storage tasks
- *(ui)* Replace pool-inflated task baselines with real settle signals
- *(solution)* Share fakes and replace timed windows with later signals
- *(solution)* Share credentials fakes and name mock HTTP statuses
- *(ui)* Click elements by selector and await Twitch state signals
- *(solution)* Plant redaction sentinels and merge platform test support
- *(script)* Pin closure, curry and deep value refusals
- *(solution)* Add shared test support and conformance crates
- *(ui)* Settle a restore failure the same way on every platform
- *(ui)* Cover focus reveal, confirm footers, modal scroll and tooltips
- *(ui)* Cover option pickers from integration seed to saved field
- *(solution)* Replace wall-clock windows and yield spins with signals
- *(solution)* Assert full values, request bodies and error variants
- *(solution)* Cover case helpers and prediction outcomes, prune redundant tests
- *(solution)* Share publishers, globals double and emulator scaffolding
- *(solution)* Replace timing waits and pin public server and webhook flows
- *(ui)* Pin case-folded scrubbing, url escaping, rule undo and preview config
- *(hotkey)* Gate the backend wait guard to linux
- *(transfer)* Compare staged paths with forward slashes on every platform
- *(ui)* Resolve shortcut defaults with the platform primary modifier
- *(ui)* Read shortcut chords through the platform resolved lookup
- *(solution)* Wait for task quiescence and move suites to their owners
- *(solution)* Cover owed behaviors and retire remaining rig debt
- *(solution)* Replace timing waits with fences and cover owed failures
- *(ui)* Cover drag selection, log tail text and log scrub rules
- *(overlays)* Scan only production sources for the send literals
- *(solution)* Merge input-only variants and drop duplicated contracts
- *(server)* Pin the exact masked token shape
- *(twitch)* Pin that runners follow the active broadcaster account
- *(tts)* Cover the shared worker thread and pin the stored engine id
- *(audio)* Cover the gate machine, sample formats and playback drop

## [0.6.3] - 2026-10-23
### ⚡ Performance
- *(storage)* Snapshot the database off the writer connection

### 🐛 Bug Fixes
- *(backup)* Include the credentials key from its overridden location
- *(backup)* Keep a resumed rollback from moving restored originals
- *(backup)* Tell the user to restart into a ready update before restoring
- *(backup)* Treat archived rows as pack import conflicts and restore them on rollback
- *(backup)* Keep network exposure and HTTP trust settings out of setups
- *(backup)* Keep import results, busy state and cleanup independent of the Home screen
- *(diagnostics)* Adapt system info and the relaunch wait to sysinfo 0.39
- *(backup)* Run Settings backup and restore through the shared transfer flows
- *(backup)* Surface busy, update-yield and boot-failure transfer outcomes
- *(packs)* Remap global names that only contain a literal percent sign
- *(setup)* Ignore voice order when deciding whether TTS needs a restart
- *(actions)* Show the clip name on Play Sound step cards
- *(actions)* Keep the action detail inside the window with long step text
- *(kick)* Treat a null stream start time as no start time
- *(chat)* Name banned viewers from the card instead of their raw id
- *(actions)* Name config problems by field label and translate every reason
- *(actions)* Keep a stored value behind an optional sharing its key
- *(twitch)* Flag planned chat disconnects as expected
- *(kick)* Flag requested closes and server reconnects as expected
- *(obs)* Flag user and shutdown disconnects as expected
- *(youtube)* Keep a reconnected chat connected and flag planned stops
- *(vtube)* Flag user and shutdown disconnects as expected
- *(transfer)* Store the schedule key as one setting
- *(transfer)* Run a never-run schedule at once instead of spinning
- *(ui)* Dim and block the whole window behind a modal
- *(ui)* Pick local times with 12-hour and daylight-saving aware steps
- *(notifications)* Cue lost donation and YouTube links and keep links armed while muted
- *(overlays)* Keep the overlay token consistent when Regenerate fails
- *(ui)* Keep the toggle return point when leaving through the unsaved-work dialog
- *(ui)* Show the overlay mauve accent as mauve on the Latte theme
- *(runtime)* Run action steps in order; bypass actions skip queue limit
- *(runtime)* Mark every event in a replay chain and show a Replay badge
- *(chat)* Ignore a bot sender on platforms without a bot account
- *(editor)* Keep Ctrl+S and Cmd+S inside the code editor on every OS
- *(ui)* Show readable labels for step and trigger select options
- *(ui)* Translate step and trigger field labels by field key
- *(twitch)* Translate Twitch step and trigger field labels
- *(ui)* Translate YouTube and Kick step and trigger field labels
- *(ui)* Translate the remaining integration step and trigger field labels
- *(ui)* Show step and trigger names and descriptions in the UI language
- *(twitch)* Translate Twitch step and trigger names and descriptions
- *(ui)* Translate YouTube, Kick and VTube step and trigger names
- *(obs)* Translate OBS step and trigger names and descriptions
- *(ui)* Translate step counts, uptime and leftover Actions screen text
- *(ui)* Show the configured script timeout and translate event feed tags
- *(twitch)* Accept @-prefixed logins and resolve categories by name
- *(platforms)* Show quick-action examples as placeholders, not values

### 📚 Documentation
- *(release)* Release v0.6.3

### 🚀 Features
- *(storage)* Inspect a stored database's schema state and credentials
- *(backup)* Write and stage passphrase-encrypted forge bundles
- *(backup)* Apply a staged restore at boot through a crash-safe journal
- *(backup)* Encrypt Backup now with a passphrase asked every time
- *(backup)* Restore a backup from Settings and report the result at boot
- *(backup)* Relaunch forge after a confirmed restore
- *(backup)* Export a full backup and import any bundle from Home
- *(registry)* List and remap the entity references in step and trigger configs
- *(backup)* Export actions with their dependencies as a pack bundle
- *(backup)* Plan and apply a pack import with conflict resolution
- *(backup)* Export packs from Home and the action editor instead of action JSON
- *(backup)* Preview and apply a pack import with per-item conflict choices
- *(backup)* Export and import a whole setup carrying only portable settings
- *(backup)* Export a setup from Home and import it with a replace confirmation
- *(types)* Add a date pattern language with en and uk names
- *(actions)* Format datetime variables inline with %name:pattern%
- *(actions)* Switch time steps to date patterns in local time
- *(actions)* Flag invalid date patterns and formats on non-dates while editing
- *(actions)* Show inline date formats on step chips and switch names live
- *(actions)* Add a variable picker with date presets to the step editor
- *(twitch)* Emit trigger timestamps as typed datetimes
- *(kick)* Emit the stream start time as a typed datetime
- *(youtube)* Emit stream start times as typed datetimes
- *(actions)* Pick variables into date and time step fields
- *(actions)* Key step config errors to their field with translated reasons
- *(actions)* Edit second and minute durations with a unit picker
- *(actions)* Edit expression fields on one compact line
- *(settings)* Add notification toggles for action failures and connection loss
- *(runtime)* Mark manual test runs and expected drops on lifecycle events
- *(runtime)* Decide when action failures and connection loss notify
- *(audio)* Play a short alert cue on the default output
- *(desktop)* Show OS notices for failed actions and play the loss cue
- *(settings)* Add the Notifications pane with failure notice and loss cue toggles
- *(transfer)* Write unattended backups with a write-only key and chosen parts
- *(settings)* Add scheduled backup settings and a shared transfer lock
- *(transfer)* Run unattended backups on a schedule with safe pruning
- *(settings)* Schedule unattended backups from the Storage pane
- *(settings)* Show storage used, notify failed backups and share one transfer lock
- *(settings)* Stop backups cleanly on quit and show what a restore replaces
- *(shortcuts)* Add save, new action, chat and feed toggles and run keys
- *(appearance)* Pick an accent color for the UI highlight
- *(storage)* Store an overlay token and reissue overlay credentials at once
- *(server)* Require an overlay token in overlay URLs
- *(overlays)* Show and regenerate the overlay token and copy tokened URLs
- *(settings)* Choose region, date, time and week start for every date in the UI
- *(backup)* Prune safety copies by count or age
- *(settings)* Choose how long safety copies are kept and clean them up
- *(actions)* Drag steps to reorder them and queue every action write
- *(chat)* Let chat sends choose a sender and skip the bot's messages
- *(twitch)* Sign in a bot account and send chat as the bot
- *(twitch)* Check the bot's moderator status and send moderator actions
- *(twitch)* Connect a bot account and choose who sends in Chat and steps

### 🚜 Refactor
- *(storage)* Probe a stored database's schema through forge-storage
- *(types)* Render every datetime through one canonical RFC 3339 form

### 🛠️ Build
- *(solution)* Optimise scrypt in dev builds
- *(deps)* Bump taiki-e/install-action from 2.87.27 to 2.87.29 (#91)
- *(deps)* Bump libc from 0.2.190 to 0.2.191 (#92)
- *(deps)* Bump objc2 from 0.6.4 to 0.6.5 (#93)
- *(deps)* Bump arboard from 3.6.1 to 3.7.0 (#94)
- *(deps)* Bump sysinfo from 0.31.4 to 0.39.6 (#95)
- *(deps)* Bump global-hotkey from 0.8.0 to 0.9.0 (#96)
- *(deps)* Move to zbus 6, tokio 1.54 and gpui v1.24.3
- *(deps)* Bump tokio, rustls-webpki and webpki roots past advisories

### 🧪 Testing
- *(storage)* Cover key override, backup key and off-writer export
- *(backup)* Cover bundle round trip, refusals, legacy archives and inspect
- *(backup)* Cover crash-safe restore apply across every journal phase
- *(backup)* Cover the passphrase rules and the credential key override
- *(backup)* Cover restore flow, close handoff and relaunch args
- *(registry)* Cover pack reference listing, remap and namespace drift
- *(backup)* Refuse a truly unknown bundle kind now that packs exist
- *(backup)* Cover pack closure, import conflicts, rollback and untrusted packs
- *(backup)* Cover pack export, import preview flow, live refresh and import routing
- *(backup)* Cover setup round trip, rollback, portability and untrusted setups
- *(backup)* Cover setup export, import confirmation, live refresh and restart
- *(hotkey)* Adapt portal tests to the zbus 6 message API
- *(backup)* Cover transfer flow routing, busy refusal and staging sweep
- *(backup)* Cover update yield, busy refusal and passphrase problems
- *(transfer)* Cover set-equal ignore profiles and literal-percent references
- *(actions)* Cover play sound step card clip name resolution
- *(types)* Pin canonical datetime text across every renderer
- *(types)* Cover date pattern parsing, rendering and legacy translation
- *(types)* Cover inline date formats, pattern cache and names language
- *(types)* Cover date text parsing and time step date patterns
- *(actions)* Cover date findings in the step-health analyzer
- *(actions)* Cover formatted variable segments and live names language
- *(actions)* Cover variable picker scope, insertion and keyboard flow
- *(actions)* Cover byte-accurate highlight ranges in step detail text
- *(twitch)* Cover datetime trigger variables and omitted timestamps
- *(platforms)* Cover typed kick and youtube stream start timestamps
- *(kick)* Cover null and absent stream start times in channel lookup
- *(moderation)* Cover display name priority in kick and youtube ban ledger
- *(actions)* Cover whole-value variable insert on datetime fields
- *(actions)* Cover keyed config problems across runners and step validation
- *(actions)* Cover field labels and typed reasons in step config problems
- *(actions)* Cover second- and minute-based duration fields across forms
- *(actions)* Cover same-key optional fields keeping or clearing their value
- *(actions)* Cover compact expression fields and variable insert into code
- *(runtime)* Cover action.done test-run flag, name and failure reason
- *(runtime)* Cover notification dedup, burst folding and loss grace
- *(platforms)* Cover expected and unexpected connection drops per platform
- *(audio)* Cover alert cue tone envelope and frequencies
- *(desktop)* Cover system notice text, plural forms and reason truncation
- *(desktop)* Cover notification settings pane and OS notice fallback
- *(transfer)* Cover scheduled backups, restore keys and category-scoped restore
- *(transfer)* Cover scheduled backup service, retention, prune and exclusivity
- *(transfer)* Cover schedule setup, single key setting and backup-now routing
- *(transfer)* Cover storage used, failure notices and shared transfer lock
- *(transfer)* Reproduce a never-run schedule that never fired
- *(transfer)* Cover restore scope, backup suspension, quit stop and backup-now toast
- *(transfer)* Wait for the stored backup time before clicking backup now
- *(shortcuts)* Cover save, run, new action and toggle shortcuts
- *(appearance)* Cover accent palette, persistence and color isolation
- *(overlays)* Cover the overlay token gate, rotation and url surfaces
- *(ui)* Cover region presets, date formats and first-day calendar
- *(ui)* Cover picker zone transitions, 12-hour stepper and live labels
- *(notifications)* Cover connection-loss announcer, poll health and cue toggle
- *(overlays)* Cover token restore failure, kept-config credential refresh and token-shaped names
- *(ui)* Cover toggled, replaced and dropped leave questions in the navigation guard
- *(ui)* Pin the overlay mauve swatch to the theme's mauve on every theme
- *(transfer)* Cover safety copy retention and update handoff waits
- *(transfer)* Cover the transfer lock change signal
- *(ui)* Cover the safety copies card and the boot prune retry
- *(runtime)* Cover queue-limit bypass runs and sequential chains
- *(runtime)* Cover replay marking across runs, schedules and chat history
- *(ui)* Cover step drag-and-drop and the per-action write queue
- *(chat)* Cover sender preference routing and bot-message trigger skip
- *(chat)* Cover every sender preference on platforms without a bot
- *(twitch)* Cover bot sign-in, per-role refresh and sender routing
- *(twitch)* Cover bot moderator status, moderator actions and cadence
- *(twitch)* Cover the bot account card, sender switch and ignore-bot forms
- *(ui)* Cover step and trigger select option labels
- *(ui)* Cover the silent locale lookup used for field labels
- *(ui)* Require Ukrainian copy for every Twitch form field
- *(ui)* Require Ukrainian copy for every YouTube and Kick form field
- *(ui)* Require Ukrainian copy for every registered step and trigger field
- *(ui)* Guard step and trigger copy and localized counts and uptime
- *(platforms)* Cover login normalization, category lookup and blank fields

## [0.6.2] - 2026-10-16
### ⚙️ Miscellaneous Tasks
- *(issues)* Add a crash issue form and a system info field to bug reports

### 🐛 Bug Fixes
- *(ui)* Translate the kit's chat badges and picker search results
- *(settings)* Report only the speech output device and scrub identities in one pass
- *(diagnostics)* Keep every prefilled issue link under the URL size cap
- *(server)* Issue fg_ prefixed bearer tokens and replace unprefixed ones
- *(emulator)* Seed the server token with the server's own generator

### 📚 Documentation
- *(release)* Release v0.6.2

### 🚀 Features
- *(ui)* Restore window size, position, monitor and state on launch
- *(settings)* Use design nav rows and one pane header, drop the queues pane
- *(settings)* Render every pane with one row, block and card style
- *(settings)* Autosave scripting limits with inline range errors
- *(settings)* Run a real update check from the version pane
- *(settings)* Grow the version pane into About with copyable system info
- *(diagnostics)* Record crashes and report them as prefilled GitHub issues

### 🚜 Refactor
- *(ui)* Move the card shell, divider and grow cell helpers into the kit
- *(ui)* Replace the per-screen section label copies with one kit label
- *(ui)* Highlight the globals inspector JSON with the kit highlighter
- *(ui)* Share one stat card from the kit across hotkeys and discord
- *(server)* Own the bearer token display mask in the server crate
- *(storage)* Share one set of epoch millisecond helpers across sqlite repos
- *(ui)* Drop the unused nav card from the kit
- *(ui)* Move the shared form field rows into the kit
- *(i18n)* Ship the kit's strings in the kit's own catalogs
- *(server)* Build overlay URLs next to the route that serves them
- *(storage)* Name the backed-up data files and folders after their owners
- *(obs)* Own the OBS event kind ids the UI listens for
- *(obs)* Match and emit every OBS event kind through one set of ids
- *(twitch)* Match and emit every Twitch event kind through one set of ids
- *(midi)* Own the MIDI event kind ids in the MIDI crate
- *(hotkeys)* Own the hotkey event kind ids in the hotkey crate
- *(runtime)* Take the stream-live signal as a plain watch receiver
- *(ui)* Keep the active theme, palette and density global in the kit
- *(runtime)* Supervise integrations from the runtime with a per-factory teardown grace
- *(storage)* Own the data directory layout in the storage crate
- *(actions)* Let runners declare their outputs and analyze steps in the registry
- *(hotkey)* Own hotkey bindings in the hotkey crate and clip hotkeys in the soundboard
- *(chat)* Model every platform as PlatformId and keep platform visuals out of the kit
- *(ui)* Share one connect page scaffold between OBS and VTube Studio

### 🛠️ Build
- *(test)* Allow a cold Windows test run to finish within the job timeout
- *(runtime)* Drop the OBS crate from the runtime's dependencies

### 🧪 Testing
- *(server)* Move the token mask tests with the mask
- *(ui)* Move the integer range entry tests with the kit form fields
- *(i18n)* Check the app and kit catalogs as one merged bundle
- *(server)* Move the overlay URL tests with the URL builder
- *(hotkeys)* Refer to the hotkey event kinds through the hotkey crate
- *(runtime)* Drive the stream-live signal with a plain watch channel
- *(ui)* Import the presentation global from the kit
- *(youtube)* Stop follow lookups racing other tests for a freed port
- *(solution)* Never reuse a freed port as an unreachable test endpoint
- *(runtime)* Cover the integration supervisor with runtime-local fakes
- *(storage)* Import the data directory layout from the storage crate
- *(actions)* Cover the step analyzer and reference tally in the registry
- *(hotkey)* Cover hotkey bindings and clip dispatch in their new crates
- *(chat)* Check platform ids and platform visuals after the enum merge
- *(ui)* Cover window placement restore, clamping and mode mapping
- *(settings)* Cover scripting limit parsing, range errors and autosave
- *(settings)* Cover update check status, system info report and scrubbing
- *(settings)* Cover speech output resolution, single-pass scrubbing and unit rounding
- *(diagnostics)* Cover crash records, issue links and report folders
- *(diagnostics)* Cover system info and crash trimming in issue links
- *(server)* Cover prefixed bearer token minting, stale token replacement and masking

## [0.6.1] - 2026-10-15
### ⚙️ Miscellaneous Tasks
- *(emulator)* Sync the lockfile to the 0.6.1 crates

### 🐛 Bug Fixes
- *(net)* Screen script and egress hosts with one public-address rule

### 📚 Documentation
- *(release)* Release v0.6.1

### 🚀 Features
- *(updates)* Keep the update toast until acted on and let a version be skipped
- *(storage)* Checkpoint before export and report the schema version
- *(updates)* Add the signed update manifest, install detection and staged download
- *(updates)* Apply a staged update under a supervisor that rolls back a failed start
- *(storage)* Read a database's schema version without opening it for writes
- *(updates)* Hand off to the update supervisor at start and report the outcome
- *(updates)* Download, verify and hand off updates from the toast
- *(updates)* Download updates automatically and offer a restart when ready

### 🚜 Refactor
- *(ui)* Move the toast queue and layer into the component kit
- *(updates)* Fetch the latest release through the shared GitHub limiter

### 🛠️ Build
- *(emulator)* Sync the emulator lockfile to 0.6.0
- *(release)* Sign an update manifest and ship per-user and app-bundle payloads
- *(release)* Run the full check suite before publishing a tag
- *(release)* Name the release commit chore(release) and keep it out of notes
- *(release)* Sync the emulator lockfile when bumping the version

### 🧪 Testing
- *(updates)* Cover skipped-version notify and the sticky two-action toast
- *(storage)* Cover standalone export, schema version and database unit files
- *(updates)* Cover manifest signing, version rule, download staging and journal
- *(updates)* Cover apply, supervision, rollback and start-up recovery
- *(storage)* Cover the read-only schema version probe
- *(updates)* Cover boot-time update notices, launch exit codes and candidate start
- *(updates)* Cover the update toast flow, close handoff and kit progress
- *(ui)* Move the toast queue tests with the kit and update their imports
- *(updates)* Move release lookup tests to the update crate and cover them
- *(net)* Cover shared public-host screening and bracketed IPv6 egress
- *(updates)* Cover the automatic update plan, silent retry and rollback memory
- *(update)* Gate the unix-only bundle helpers off Windows builds

## [0.6.0] - 2026-10-14
### ⚙️ Miscellaneous Tasks
- *(toolchain)* Pin Rust 1.99.0 and clear the lints it adds
- Release

### ⚡ Performance
- *(storage)* Prune action history in bounded chunks
- *(desktop)* Open the database once during boot

### 🐛 Bug Fixes
- *(chat)* Never count bots or forge's own messages as chat activity
- *(kick)* Keep broadcaster, bot, VIP and founder badges on chat rows
- *(chat)* Consume own echoes for any author and apply the bot list everywhere
- *(tts)* Speak as the viewer who triggered the action
- *(platforms)* Keep one live source per platform and drop it on disconnect
- *(tts)* Scope viewer voice aliases to the platform that set them
- *(tts)* Match alias names case-insensitively when switching voices
- *(platforms)* Translate reward manager messages
- *(ui)* Match MIDI, hotkeys and server screens to the design
- *(ui)* Select a picker row when its id is pasted
- *(obs)* Fill scene and source pickers in action steps
- *(vtube)* Fill model, hotkey and expression pickers in action steps
- *(obs)* Pick scenes and audio sources in trigger settings
- *(ui)* Show friendly connect errors and align OBS and Discord screens
- *(discord)* Let webhook posts ping roles with an opt-in for @everyone
- *(discord)* Apply the mention policy to file captions
- *(overlays)* Accept spaced and uppercase stage ids in overridden markup
- *(overlays)* Show animation preset names and round timings in the editor
- *(platforms)* Fail steps aimed at disabled integrations and bound their lifecycle
- *(scripting)* Fail script sends aimed at disabled integrations
- *(scripting)* Fail quick actions and editor runs aimed at disabled integrations
- *(home)* Show live connection state for enabled integrations
- *(ui)* Lead core and integration breadcrumbs back to the hub
- *(integrations)* Close dead ends in connect, failed and run-history flows
- *(actions)* Report instant test-run failures instead of a paused queue
- *(chat)* Send blank-target broadcasts and fail when no platform is on
- *(chat)* Deliver script whispers privately and replies as threaded replies
- *(chat)* Send composer messages only to running platforms
- *(obs)* Explain preview scene failures when Studio Mode is off
- *(ui)* Show the picker keyboard ring only after arrow keys
- *(ui)* Fit the event feed kind column and highlight hovered rows
- *(integrations)* Open and highlight every hub card like the built-in ones
- *(actions)* Merge the branch back arrow and Steps crumb into one control
- *(settings)* Remove the empty notifications section
- *(tts)* Put the dashboard sections on plates like the other screens
- *(donations)* Show and save the Donatello poll interval while it is disabled
- *(obs)* Tell the user when OBS rejects the saved password
- *(overlays)* Hide the sound settings on latest value overlays
- *(scripting)* Give script editor runs the latest value API
- *(server)* List active viewers from every chat platform
- *(kick)* Skip chat viewers without a username
- *(ui)* Keep code highlighting right after edits to open strings and json keys
- *(overlays)* Reload generated source in code mode after design changes
- *(overlays)* Show the missing overlay type notice once in bindings
- *(storage)* Keep scheduled runs readable when one row cannot decode
- *(scheduler)* Cancel pending scheduled runs when their action is deleted
- *(scheduler)* Signal scheduled list changes from the archive transaction itself
- *(queues)* Count down scheduled runs evenly and follow action renames
- *(scheduler)* Show current action names and hide unused late tolerance
- *(kick)* Route Kick API, chat socket and token refresh via endpoint overrides
- *(youtube)* Route Data API, uploads and token refresh via endpoint overrides
- *(youtube)* Report the broadcast id when a chat ends and stop polling it
- *(ui)* Save text fields when tab moves focus to the next field
- *(ui)* Enforce integer field bounds in config forms and step dialogs
- *(kick)* Show when the poller loses Kick authorization
- *(kick)* Track poller authorization per endpoint so it does not flap
- *(ui)* Keep tab focus inside an open dialog
- *(tts)* Strip Twitch emotes from chat and reward speech
- *(actions)* Keep every file step inside one files folder
- *(twitch)* Refresh the token expiry countdown after every token refresh
- *(twitch)* Drop gift-sub recipient variables Twitch never fills
- *(ui)* Run the graceful shutdown and exit cleanly when the window closes
- *(storage)* Checkpoint and truncate the write-ahead log on shutdown
- *(ui)* Quit forge when its window closes on macOS too
- *(kick)* Send Kick chat through the shared rate limiter
- *(server)* Send nosniff on served files and close sockets that join during a restart
- *(twitch)* Route token refresh and device login via an endpoint override
- *(ui)* Use endpoint overrides in Twitch and YouTube sign-in flows
- *(kick)* Use endpoint overrides in the Kick sign-in flow
- *(chat)* Accept any case for chat targets and fail on unknown ones
- *(triggers)* Count a gift event as at least one gift on every platform
- *(ui)* Replay the inspected event from the event feed
- *(actions)* Finish writing a file before the write step reports success
- *(core)* Stop timers and scheduled runs first when forge shuts down
- *(core)* Wake the trigger evaluator when forge shuts down
- *(ui)* Leave undo history untouched when Esc cancels a composition
- *(tts)* Cap the queued speech estimate by the maximum duration
- *(ui)* Surface settings and server load failures and apply queue changes live
- *(ui)* Include actions with channel point triggers in the Points filter
- *(ui)* Pulse the live dots on Home
- *(chat)* Drop the misleading watch time from the viewer card
- *(tts)* Refuse moving a voice alias onto a taken viewer and reload the stored id
- *(chat)* Send viewer card moderation to the viewer's own platform
- *(tts)* Keep a blocked voice alias's engine when it is edited
- *(chat)* Target Twitch card actions by viewer id instead of display name
- *(storage)* Close the writer last so shutdown leaves no WAL files
- *(twitch)* Treat unbanning a user who is not banned as success
- *(kick)* Cut an interpolated ban reason to Kick's 100 character limit
- *(chat)* Refresh YouTube and Kick bans after card moderation and on tab show
- *(storage)* Create an overlay's id, position and row in one transaction
- *(storage)* Stamp saved actions with the current format version
- *(storage)* Sweep stale incoming media files at startup
- *(storage)* Reject malformed stored media blob ids
- *(storage)* Validate media blob ids when deserializing
- *(server)* Ignore a played verdict for an audio clip the page never fetched
- *(server)* Answer the overlay favicon request with no content
- *(runtime)* Stop recording loop steps past the first hundred iterations
- *(runtime)* Carry action chain depth on events so slow loops still stop
- *(runtime)* Keep a running step's depth when its event leaves the ring
- *(chat)* Color viewer names with the shared accent hash
- *(settings)* Keep the log level unchanged when applying it fails
- *(vtube)* Explain closed and unresponsive connection failures
- *(ui)* Translate month and weekday names in the date picker
- *(ui)* Size code fields to their content within a row range
- *(ui)* Indent the selected lines when Tab is pressed over a selection
- *(overlays)* Tell the user when overlay pages fail to rebuild
- *(soundboard)* Release a pad when its clip never started playing
- *(actions)* Mark clips whose file is missing in the clip picker
- *(soundboard)* Leave a replayed pad alone when an earlier play stops early
- *(actions)* Refuse to save a step its runner rejects
- *(actions)* Offer only duration units that can hold a nonzero amount
- *(discord)* Keep deleted webhooks from returning after the startup sync
- *(vtube)* Register with VTube Studio as Forge
- *(twitch)* Report the chat session as disconnected after a forced stop
- *(audio)* Pair each fan-out route verdict with its own start
- *(pipeline)* Censor blocked words wrapped in punctuation
- *(tts)* Say censored words become [beep], not ***
- *(pipeline)* Map output preview marks through recorded edits
- *(hotkey)* Read keyboards plugged in after start on Linux
- *(hotkey)* Bind portal shortcuts once and recover after a portal restart
- *(hotkey)* Recreate a lost portal session before the next bind
- *(server)* Name YouTube and VTube event sources youtube and vtube
- *(obs)* Honor auto-reconnect off for the first connect attempt
- *(vtube)* Honor auto-reconnect off live and show why connect failed
- *(tts)* Speak the voice chosen by overlay shows and scripts
- *(tts)* Show the macOS engine icon for macOS voice aliases
- *(twitch)* Send shield mode updates as PUT
- *(twitch)* Keep a known shield state when the connect-time check fails
- *(chat)* Count a viewer's messages from the same history the dialog shows
- *(chat)* Let the history dialog scroll through every counted message
- *(chat)* Keep loaded history rows when an older page fails and offer a retry
- *(vtube)* Time out the caller before dropping an unresponsive session

### 📚 Documentation
- *(readme)* State the pinned Rust 1.99 toolchain
- *(release)* Release v0.6.0

### 🚀 Features
- *(runtime)* Publish whether the stream is live from platforms and OBS
- *(triggers)* Fire actions on an interval, gated by live state and chat
- *(triggers)* Show timer settings and summaries in the trigger screens
- *(triggers)* Show translated labels instead of raw keys in config forms
- *(tts)* Pick a platform for each voice alias in the aliases tab
- *(platforms)* Add a managed-collection capability for integrations
- *(twitch)* Manage channel point rewards as a collection
- *(platforms)* Manage integration collections from a quick-action modal
- *(twitch)* Pick channel point rewards by name in actions and triggers
- *(overlays)* Let overlays fill the browser source with percent margins
- *(overlays)* Size overlays and their margins for the OBS browser source
- *(overlays)* Add entrance, text and exit animation presets
- *(overlays)* Pick animation presets and see their timing in the editor
- *(platforms)* Declare integrations with ids, categories and ownership
- *(storage)* Remember which integrations are enabled, seeded from setup
- *(platforms)* Start and stop integrations at runtime by their enabled state
- *(integrations)* Add the integrations hub and an enabled-only sidebar
- *(integrations)* Add the first-run welcome and a disabled-integration page
- *(integrations)* Flag steps, triggers and hotkeys hit by a disabled integration
- *(triggers)* Mark inactive triggers in the trigger editor
- *(integrations)* Flag steps of failed integrations and hide disabled chat filters
- *(chat)* Send messages from the chat composer to the chosen platforms
- *(storage)* Replace the migration chain with a baseline and adopt existing databases
- *(storage)* Explain data folders that need an older forge first
- *(donations)* Add the donation event, trigger, money values and provider contract
- *(chat)* Flag the first message forge sees from each viewer
- *(donations)* Record each donation once in a persistent ledger
- *(donations)* Poll Donatello for new donations
- *(donations)* Poll a monobank jar for new donations
- *(donations)* Announce new donations once and add a test donation action
- *(donations)* Set up Donatello and monobank from their integration pages
- *(storage)* Keep the latest value per widget slot across restarts
- *(overlays)* Track the latest donation across restarts for widgets and scripts
- *(overlays)* Add a latest value overlay that stays current across reconnects
- *(overlays)* Show and reset the latest value from the overlay editor
- *(ui)* Add undo and redo to text fields through a shared editing core
- *(ui)* Add syntax highlighting for HTML, CSS and JavaScript
- *(overlays)* Edit overlay source in a code editor with gutter and wrap
- *(overlays)* Declare the api, bindings and keys an overlay page can use
- *(overlays)* Show the page bindings reference next to the code editor
- *(ui)* Indent and outdent selected lines with tab and shift-tab
- *(ui)* Edit scripts, code steps and json globals in the code editor
- *(donations)* Hold missed donations until a donation overlay connects
- *(ui)* Keep place on script format and edit form code fields as code
- *(storage)* Store scheduled action runs with keyed replace and claim
- *(scheduler)* Run scheduled actions through their queues at due time
- *(scheduler)* Add steps to schedule an action and cancel a scheduled run
- *(queues)* List scheduled runs with run now and cancel
- *(scripting)* Schedule and cancel action runs from scripts
- *(twitch)* Sync creator goals on every connect
- *(scheduler)* Hold due runs until a paused queue resumes
- *(overlays)* Tell chat overlay pages which platform a message came from
- *(ui)* Ask before leaving a screen or closing with unsaved code
- *(ui)* Save with Ctrl/Cmd-S and leave the code editor with Esc
- *(ui)* Add emote stripping toggles, trigger source chips and voice gate retry
- *(storage)* Key chat history by viewer id and keep the last messages per viewer
- *(chat)* Record the viewer id and trim each viewer to the last messages
- *(chat)* Key the viewer card by platform and viewer id
- *(chat)* Allow unlimited chat history per viewer
- *(chat)* Show a viewer's saved messages on the viewer card
- *(chat)* Open a viewer's saved messages in a dialog from the card
- *(tts)* Set or block a viewer's TTS voice from the viewer card
- *(twitch)* Look up a viewer's channel follow date
- *(youtube)* Look up a viewer's channel subscription date
- *(chat)* Show the follow date on the viewer card
- *(twitch)* Let moderation, shoutout and whisper steps target a user id
- *(platform)* Add an optional ban list capability
- *(twitch)* List the channel's active bans and timeouts
- *(chat)* Add a Banned tab listing Twitch bans with unban
- *(storage)* Add a ban ledger for platforms without a ban list API
- *(youtube)* Keep bans in the ledger so unban survives a restart
- *(kick)* Keep bans in the ledger and list them for the Banned tab
- *(chat)* Unban YouTube and Kick rows and keep the Banned tab steady
- *(storage)* Keep action history for its own number of days
- *(actions)* Bound the schedule delay by the selected unit
- *(triggers)* Explain each permission rung for the trigger's platform
- *(actions)* Edit step durations as an amount with a unit
- *(pipeline)* Report applied replacements per preview stage
- *(tts)* Colour each filter's replacements in the live preview
- *(tts)* Match literal replacements as whole words by default
- *(obs)* Show why OBS could not connect while disconnected
- *(tts)* Pick an installed engine voice in the speak step
- *(overlays)* Pick the speech voice from installed voices and flag a missing one
- *(twitch)* Toggle shield mode from one live-state quick action
- *(overlays)* Add sparks, assemble and glow burst particle entrances

### 🚜 Refactor
- *(overlays)* Name page contract properties from the shared metrics
- Delete repository, limiter and platform methods nothing calls
- *(obs)* Remove the raw request step that could never run
- *(chat)* Bind each history dialog to one viewer
- *(storage)* Drop the unused whole-table prune from history and event log
- *(server)* Run the audio clip store on the tokio clock
- *(server)* Drop the abort shortcut only tests used
- *(runtime)* Pass core sub-action dependencies as one struct
- *(overlay)* Size kind previews from the one metrics table
- *(runtime)* Drop the unused argument-free condition evaluation
- *(actions)* Decode step chains with the runtime decoder
- *(youtube)* Share the quota budget through an owned handle
- *(platforms)* Share credential storage error mapping across platforms
- *(twitch)* Receive chat through the platform connect and event stream
- *(types)* Drop the platform scope constructor only tests used
- *(chat)* Drop the link segment no platform ever produces
- *(hotkey)* Take the input device directory as a parameter
- *(hotkeys)* Split the hotkeys screen into focused modules
- *(overlays)* Group the overlays screen state by responsibility
- *(actions)* Split the step dialog into focused modules
- *(soundboard)* Split the soundboard screen into focused modules
- *(actions)* Split the action editor into focused modules
- *(tts)* Name every engine id once
- *(storage)* Drop the viewer message counter nothing reads

### 🛠️ Build
- *(deps)* Bump rustls to 0.23.45 in the emulator
- *(deps)* Bump source-map-js to 1.2.2 in pageprobe
- Check out embedded text assets with LF line endings on every OS
- *(deps)* Bump taiki-e/install-action from 2.87.21 to 2.87.22 (#81)
- *(deps)* Bump notify-rust from 4.18.0 to 4.18.1 (#82)
- *(deps)* Bump rubato from 5.0.0 to 5.0.1 (#83)
- *(deps)* Bump libc from 0.2.189 to 0.2.190 (#84)
- *(build)* Run lint and tests on all OSes before release and manual builds
- *(build)* Test the release build in place instead of a separate test stage
- *(deps)* Bump taiki-e/install-action from 2.87.22 to 2.87.27 (#85)
- *(deps)* Bump midir from 0.11.0 to 0.11.1 (#86)
- *(deps)* Bump notify-rust from 4.18.1 to 4.18.2 (#87)
- *(deps)* Bump serde_json from 1.0.151 to 1.0.152 (#88)
- *(deps)* Bump tokio-util from 0.7.19 to 0.7.20 (#89)
- *(deps)* Bump jiff from 0.2.37 to 0.2.38 (#90)
- *(deps)* Bump gpui and gpui_platform to zed v1.23.3
- *(deps)* Bump rustls to 0.23.46 for the October TLS advisories

### 🧪 Testing
- *(runtime)* Cover the stream-live signal and platform attribution
- *(runtime)* Cover interval timers and targeted tick matching
- *(chat)* Cover bot filtering, the own-echo ledger and Kick badges
- *(tts)* Cover speaker identity, alias fallback and per-viewer limits
- *(triggers)* Cover timer summaries, cooldown gating and the timers filter
- *(platforms)* Cover live-source replacement and trigger label translations
- *(tts)* Cover platform-scoped voice aliases
- *(tts)* Cover case-insensitive alias switching
- *(platforms)* Cover managed reward collections
- *(emulator)* Fake channel point rewards
- *(platforms)* Cover reward pickers and manager connection states
- *(ui)* Cover catalog-backed pickers in action steps
- *(ui)* Follow catalog pickers in trigger forms
- *(overlays)* Cover source-box sizing, margins and their migration
- *(overlays)* Cover overlay sizing, margins, look carry and sizing notice
- *(discord)* Cover allowed_mentions per toggle and webhook secret redaction
- *(emulator)* Add a fake Discord webhook receiver and go-live ping scenario
- *(discord)* Expect the default mention policy on file uploads
- *(overlays)* Cover motion presets, exit tail and override scan
- *(overlays)* Cover motion id scan, timing line and notices
- *(overlays)* Expect translated preset names in the timing line
- *(platforms)* Cover integration lifecycle, gating and enabled-state seeding
- *(platforms)* Cover targeted send gating and lifecycle bounds
- *(scripting)* Cover script sends and quick actions aimed at disabled integrations
- *(integrations)* Cover the hub, reference tally and enabled-only sidebar
- *(integrations)* Cover first-run welcome, disabled page and enabled-only tally
- *(integrations)* Cover inline disabled-integration states and switch watch
- *(home)* Cover connection mirror and hub breadcrumb navigation
- *(integrations)* Cover connect follow-up, failed page and run-history jumps
- *(integrations)* Cover failed-integration gating and instant test-run halt
- *(chat)* Cover blank-target broadcasts and the no-platform refusal
- *(emulator)* Pass the mention policy to the Discord file upload
- *(emulator)* Add a fake OBS WebSocket server with connection and trigger scenarios
- *(chat)* Cover reply and whisper intent routing and whisper privacy
- *(emulator)* Add a fake Twitch whisper endpoint and a script whisper scenario
- *(chat)* Cover composer send planning, delivery tracking and target availability
- *(emulator)* Add a core chat send request scenario for the Twitch endpoint
- *(chat)* Cover running-only platform reach for composer send planning
- *(storage)* Drop tests of one-off legacy data migrations
- *(storage)* Verify baseline schema equivalence and journal adoption
- *(storage)* Cover the pre-baseline boot screen text and state
- *(obs)* Cover studio mode error mapping
- *(emulator)* Fake OBS studio mode and preview scene scenario
- *(ui)* Cover the picker keyboard ring visibility
- *(donations)* Cover money parsing, donation events and the donation trigger
- *(chat)* Cover first-time chatter detection and the viewer identity envelope
- *(emulator)* Add a first-time chatter filter scenario
- *(storage)* Keep baseline and journal tests valid past the newest migration
- *(donations)* Cover the donation ledger repository
- *(endpoints)* Pin the Donatello production endpoint
- *(donations)* Cover the Donatello poller, token check, normalization and redirect policy
- *(emulator)* Add a fake Donatello API
- *(donations)* Cover the monobank poller, token check, windows and redirect policy
- *(emulator)* Add a fake monobank API
- *(donations)* Cover ingest, the test donation step and the donation factory
- *(emulator)* Drive donation services and forge restarts from scenarios
- *(donations)* Cover the donation settings page and service wiring
- *(emulator)* Run fake Donatello and monobank alone with stdin injection
- *(storage)* Cover latest value upsert, listing and slot reset
- *(overlays)* Cover the latest value projector, feeds and read surfaces
- *(emulator)* Check donations and cheers fill the latest donation slot
- *(emulator)* Keep events published while forge boots after a restart
- *(overlays)* Cover the latest look content, slot binding, push and box metrics
- *(emulator)* Read a reopened overlay page from its first frame
- *(overlays)* Cover the latest look preview, reset flow and editor status
- *(chat)* Cover active viewers, empty Kick usernames and latest values in editor runs
- *(ui)* Cover undo grouping, history limit and IME edits in the shared text buffer
- *(ui)* Cover html, css, js, json and rhai highlighting and token colors
- *(ui)* Cover code editor incremental relex, indent newline and line geometry
- *(overlays)* Guard the page contract against drift from the runtime asset
- *(overlays)* Cover bindings intro highlighting and label coverage in en and uk
- *(ui)* Cover block indent and outdent of selected lines
- *(ui)* Cover code field bodies and gating in the sub-action form
- *(donations)* Cover holding missed donations until an overlay connects
- *(ui)* Drop the unused input handle from the config form commit helper
- *(ui)* Cover in-place script format caret, code editor blur commits and form code fields
- *(storage)* Cover scheduled run keyed replace, claim, settle and cascade
- *(scheduler)* Cover scheduled run hand-off, catch-up, provenance and caps
- *(scheduler)* Cover schedule and cancel steps, shared datetime input and claim atomicity
- *(scheduler)* Cover archive cancelling pending runs and its revision bump
- *(queues)* Cover scheduled run countdown, reason labels and plural forms
- *(scripting)* Build script hosts without a scheduler in runner tests
- *(scripting)* Cover script scheduling options, name lookup and limits
- *(scheduler)* Cover the skip-if-late toggle and the unknown scheduled-run count note
- *(twitch)* Cover creator goal sync on connect and the synced flag
- *(emulator)* Serve creator goals and check they fill an overlay on connect
- *(scheduler)* Cover scheduled runs waiting for a paused queue
- *(emulator)* Add a fake VTube Studio API with hotkey, trigger and auth scenarios
- *(kick)* Prove each endpoint override reaches its Kick client
- *(emulator)* Add a fake Kick with chat, gift, stream and refresh scenarios
- *(youtube)* Prove each endpoint override reaches its YouTube client
- *(emulator)* Add a fake YouTube with chat, super chat, broadcast and refresh scenarios
- *(youtube)* Pin chat-ended offline broadcast id, no re-poll and discovery cadence
- *(kick)* Pin poller auth-required transition, single warning and recovery
- *(ui)* Pin tab and shift-tab commit-then-move-focus on text inputs
- *(ui)* Pin integer bound clamping in config forms and step dialog submit
- *(kick)* Pin per-endpoint auth tracking without flapping
- *(emulator)* Align chat-command and YouTube end scenarios with forge behavior
- *(overlays)* Pin chat platform delivery from the sender and explicit overrides
- *(tts)* Cover Twitch emote stripping from chat and learned reward codes
- *(actions)* Cover the shared files-folder sandbox across all file steps
- *(twitch)* Cover token expiry publication on every refresh path and the bundle bridge
- *(youtube)* Make the chat-ended discovery cadence test deterministic
- *(ui)* Cover the unsaved-work leave guard, its dialog and the script editor
- *(twitch)* Assert gift-sub payload and variables carry no recipient
- *(storage)* Cover write-ahead log truncate on pool close
- *(ui)* Cover quit teardown claim and finish
- *(twitch)* Cover OAuth endpoint override for refresh and device flow
- *(server)* Cover nosniff on served files and socket close on shutdown
- *(kick)* Cover sign-in flow routing through endpoint overrides
- *(youtube)* Cover sign-in flow routing through endpoint overrides
- *(server)* Pin auth rejection reason in the error display
- *(chat)* Cover case-insensitive chat targets and unknown target failures
- *(triggers)* Pin the one-gift floor on gift counts across platforms
- *(kick)* Serialize sign-in tests that bind the fixed callback port
- *(server)* Reserve restart-test ports outside the ephemeral range
- *(ui)* Cover event replay id parsing, failure text and the in-flight flag
- *(core)* Cover stopping timers and scheduled runs on shutdown
- *(core)* Drive the evaluator backlog test through the stop handle
- *(core)* Cover waking and draining the trigger evaluator on shutdown
- *(ui)* Cover the save chord and leaving the code editor with Esc
- *(ui)* Cover undo and redo history after Esc cancels a composition
- *(tts)* Cover the queued speech estimate cap
- *(ui)* Cover emote toggles, trigger chips, queue live apply and persist failure toasts
- *(obs)* Drop raw request coverage with the removed step
- *(ui)* Follow the trigger filter membership rename
- *(ui)* Cover Points filter membership from channel point triggers
- *(chat)* Drop watch time assertions with the removed field
- *(storage)* Follow the per-viewer chat retention contract
- *(storage)* Cover viewer-keyed chat retention and alias upsert
- *(tts)* Cover voice alias re-key refusal and stored-id hot reload
- *(chat)* Follow per-batch viewer retention in persistence tests
- *(chat)* Cover viewer id mapping and per-batch viewer retention
- *(chat)* Follow the viewer identity key in chat tests
- *(chat)* Cover viewer identity keys and the per-viewer limit setting
- *(chat)* Expect zero to mean an unlimited per-viewer history
- *(chat)* Cover per-platform viewer actions and unlimited history
- *(chat)* Pass a chat history repo to the chat view under test
- *(chat)* Cover viewer card history load, merge and live append
- *(chat)* Drop inline card history tests replaced by the dialog
- *(chat)* Cover the viewer history dialog and live moderation marks
- *(chat)* Drop history tests for removed viewer switching
- *(tts)* Import voice ids after the alias form moved
- *(tts)* Cover setting and blocking a viewer's TTS voice from the card
- *(twitch)* Cover follow lookup mapping and short-circuits
- *(tts)* Keep a blocked alias's engine through edit and unblock
- *(emulator)* Serve channel followers from injected follows
- *(emulator)* Pass endpoints to the twitch credentials manager
- *(youtube)* Cover subscription lookup mapping and short-circuits
- *(emulator)* Serve youtube subscriptions from seeded subscribers
- *(chat)* Give test builtin objects no follow lookup
- *(chat)* Cover follow lookups on the viewer card
- *(chat)* Expect Twitch card steps to carry the viewer id
- *(twitch)* Cover id-or-login targeting across moderation and whisper steps
- *(storage)* Assert close leaves no WAL or SHM files across repeated cycles
- *(twitch)* Cover the ban list mapping and the unban not-banned rule
- *(emulator)* Serve twitch banned users and unban routes
- *(chat)* Give test builtin objects no ban list
- *(chat)* Cover the Banned tab ban list, relist debounce and unban
- *(storage)* Give test data providers a ban ledger accessor
- *(storage)* Cover ban ledger merge rules, expiry, ordering and migration
- *(youtube)* Pass a ban ledger to youtube moderation and chat under test
- *(youtube)* Cover the ban ledger in moderation, chat poller and ban list
- *(kick)* Pass a ban ledger to kick moderation and chat under test
- *(kick)* Cover the ban ledger in moderation, chat, reason and ban list
- *(chat)* Allow unban on YouTube and Kick rows in Banned tab tests
- *(chat)* Cover YouTube and Kick unban, hidden relist, depth and unban suppression
- *(chat)* Expect ledger groups to relist whenever Banned is shown
- *(chat)* Cover YouTube and Kick relist after card ban, timeout and tab show
- *(storage)* Use well-formed blob ids in media fixtures
- *(storage)* Cover overlay create races, action format stamps and media id checks
- *(storage)* Drop mocks and tests of the removed whole-table prune
- *(storage)* Cover chunked retention pruning and media id deserialization
- *(storage)* Cover separate action history retention windows
- *(server)* Stop test servers gracefully and expect ignored unfetched verdicts
- *(server)* Cover clip expiry, early verdicts and the favicon route
- *(runtime)* Register core sub-actions through the dependency struct
- *(overlay)* Compose previews with an explicit sizing
- *(runtime)* Evaluate conditions against an empty argument stack
- *(runtime)* Drop lineage walk tests and build events with a depth
- *(runtime)* Cover causation depth inheritance, held lineages and replay
- *(runtime)* Cover the loop run-history cap and its summary row
- *(overlay)* Size each kind's preview from its own base text size
- *(runtime)* Stop self-loops whose steps flood their events out of the ring
- *(runtime)* Cover held step lineages in concurrent and nested runs
- Read the key of an amount with unit field
- *(actions)* Cover schedule delay bounds per selected unit
- *(ui)* Drop the case that pinned Tab replacing an in-line selection
- *(desktop)* Give the test backend a working media library
- *(ui)* Cover the latest editor, picker, chat, diagnostics and overlay fixes
- *(soundboard)* Settle pads from the reported play outcome
- *(actions)* Build the actions screen with a clip library
- *(soundboard)* Pin each play outcome the player reports
- *(actions)* Cover the missing-file marker in the clip picker
- *(soundboard)* Expect an early stop to be settled by its finish event
- *(actions)* Cover refusing to save a step its runner rejects
- *(triggers)* Cover per-platform permission rung meanings
- Read the key of a duration field
- *(actions)* Cover step durations edited as an amount with a unit
- *(actions)* Cover duration units that can only hold zero
- *(youtube)* Build quota-using parts with the shared quota handle
- *(twitch)* Build bundles over a connected platform
- *(twitch)* Cover the single platform-owned session, teardown and event burst
- *(discord)* Pin webhook edits made during the startup listing
- *(youtube)* Pin one quota budget across shared handles
- *(platforms)* Pin credential storage error mapping
- *(twitch)* Pin the disconnected report and token save on a forced chat stop
- *(tts)* Build the preview config through its public path
- *(pipeline)* Cover punctuation-wrapped blocklist hits
- *(tts)* Cover preview mark tints and spoken marks
- *(audio)* Fail a fan-out route whose verdict the test dropped
- *(pipeline)* Cover preview marks through every stage
- *(tts)* Build literal rules with the inside-words flag
- *(pipeline)* Cover whole-word replacements and combined output marks
- *(tts)* Cover the inside-words toggle from modal to storage and builder
- *(kick)* Cover quick actions across the chat connection lifecycle
- Guard the first message-hinted variable and keep tests off real hosts
- *(platforms)* Route endpoint fixtures to a closed loopback port
- Build platform scopes directly and drop link segment cases
- *(hotkey)* Merge error display checks into one table
- *(hotkey)* Cover portal triggers, session loss and evdev device lifecycle
- *(hotkey)* Cover the portal session state machine and input dir watcher
- *(events)* Pin flat youtube and vtube wire names
- *(integrations)* Pin auto-reconnect off parking and the connect failure banner
- *(tts)* Build speak requests and show speech with the voice field
- *(tts)* Pin engine voice routing, missing-voice refusal and the speech failure toast
- *(twitch)* Pin the live shield toggle and its quick action reload
- *(overlay)* Pin particle entrances to the form and the page engine
- *(twitch)* Keep a notified shield phase through a failed connect check
- *(hotkey)* Keep the mock portal session sender quiet off Linux
- *(chat)* Follow the shared viewer message ledger
- *(chat)* Page viewer history through a cursor
- *(chat)* Pin the viewer message tile to the paged history rows
- *(storage)* Build viewers without the dropped message counter
- *(chat)* Pin the viewer history to its loaded rows when an older page fails
- *(storage)* Migrate viewers to 53 without the message counter
- *(storage)* Make the retention pruner tests independent of runner speed
- *(solution)* Replace wall-clock deadlines with event waits and hang guards
- *(vtube)* Pin the request deadline and unresponsive drop on a frozen clock

## [0.5.5] - 2026-09-30
### ⚙️ Miscellaneous Tasks
- *(deps)* Bump taiki-e/install-action from 2.87.15 to 2.87.20 (#75)
- *(deps)* Bump thiserror from 2.0.20 to 2.0.21 (#76)
- *(deps)* Bump rand from 0.10.2 to 0.10.3 (#77)
- Remove comments added since the last release
- Remove comments across the codebase, keep only SAFETY and CLI help
- *(deps)* Bump taiki-e/install-action from 2.87.20 to 2.87.21 (#80)
- Release

### ⚡ Performance
- *(runtime)* Match triggers against an in-memory catalog, not storage
- *(runtime)* Give lossless consumers their own priority and bulk lanes
- *(storage)* Batch history writes on one writer, reads on a pool
- *(ui)* Grow the layout stack, block App Nap and prewarm fonts
- *(ui)* Blink carets only when focused and pause UI ticks while hidden

### 🐛 Bug Fixes
- *(awake)* Keep the Windows power request reason alive with the request

### 📚 Documentation
- *(contributing)* Match the current crates, toolchain and workflow
- *(storage)* Describe the schema mismatch outcome as it happens
- *(readme)* Retake screenshots in one theme
- *(release)* Release v0.5.5

### 🚀 Features
- *(ui)* Show dropped events in the footer, on Home and in chat
- *(queues)* Update queue depths live from the scheduler
- *(storage)* Keep a configurable week of events, skip chat noise
- *(awake)* Keep the system and display awake while forge runs
- *(storage)* Let subscribers await catalog changes
- *(obs)* Publish whether OBS is streaming as an owned signal
- *(ui)* Open every select as a compact dropdown under its trigger
- *(awake)* Show stay-awake in the footer and add its Settings toggle

### 🛠️ Build
- *(deps)* Stop Dependabot from bumping gpui and gpui_platform
- *(deps)* Bump gpui and gpui_platform to zed v1.21.0

### 🧪 Testing
- *(emulator)* Add a throughput stress mode with ramp and latency tracing
- *(runtime)* Cover catalog freshness and repair targets for it
- *(server)* Run window tests on real time around a clock jump
- *(runtime)* Cover delivery lanes, drop accounting and the event ring
- *(storage)* Cover batched writes, bounded WAL and exit accounting
- *(ui)* Cover chat gap rows and event loss accounting
- *(queues)* Cover live queue depths and annotation-safe chat eviction
- *(events)* Cover event retention and chat telemetry storage
- Run paused-clock socket tests on real time around clock jumps
- *(awake)* Cover the stay-awake supervisor, handle and opt-out
- *(twitch)* Bound session waits on real time
- *(ui)* Cover the dropdown, picker keys, caret blink and presence gate

## [0.5.4] - 2026-09-25
### ⚙️ Miscellaneous Tasks
- *(toolchain)* Pin Rust 1.98.1 and clear the lints it adds
- *(emulator)* Sync the lockfile with the server's dependencies
- Release

### 🐛 Bug Fixes
- *(soundboard)* Fail an empty output route instead of panicking
- *(ui)* Spell every ellipsis as three dots
- *(ui)* Translate the route fallback and count the pages on an overlay
- *(ui)* Keep a typed case match value when the field loses focus
- *(ui)* Lay the overlay type tiles out in rows of three
- *(runtime)* Keep a queue's buffered tasks when its concurrency changes
- *(ui)* Close modals on Escape, show busy buttons and load errors
- *(runtime)* Keep a queue's slot when its concurrency changes
- *(runtime)* Hold a lowered queue limit for the next dispatch too
- *(runtime)* Run each action as its own task so queues run in parallel
- *(runtime)* Stop a wait step as soon as its run is cancelled
- *(ui)* Release a pad claim with no outcome and translate refusals
- *(actions)* Leave a loop's own break and continue unflagged
- *(core)* Match trigger kinds only at a segment boundary
- *(twitch)* Stop sessions on shutdown and share one credentials manager
- *(ui)* Never drop a chat send request silently when the bus lags
- *(twitch)* Report a chat message Twitch dropped instead of as sent
- *(ui)* Report a bus lag once instead of feeding it forever
- *(tts)* Replace text case-insensitively without slicing mid-character
- *(tts)* Hold a clip paused mid-synthesis and time out a stuck engine
- *(audio)* Stop, share and pause overlay clips as the route promises
- *(overlays)* Keep a retained overlay's stored and sent content in step
- *(tts)* Keep waiting for a speech when the event stream lags
- *(obs)* Time out every request and recover from a drop mid-connect
- *(storage)* Make global, user variable and action flag writes atomic
- *(runtime)* Bind variables as data in strings, math and conditions
- *(runtime)* Run a called action in its own random or concurrent mode
- *(runtime)* Fail out-of-range random, time and decrement inputs
- *(runtime)* Bind variables as data in a wait-until condition
- *(server)* Apply token changes live and harden paths, hosts and limits
- *(server)* Cap connections per host and close silent sockets early
- *(ui)* Cap the live chat feed and keep viewer summaries incremental
- *(ui)* End an integration screen's bus tasks when it closes
- *(ui)* Describe the chat display limit as the live feed cap
- *(ui)* Follow the health stream of a builtin connected from its screen
- *(storage)* Keep the server up and flag lost logins on a key mismatch
- *(platforms)* Ask to sign in again when a stored login cannot be read
- *(storage)* Leave the self-minted server token out of lost logins
- *(vtube)* Route VTS errors, fix pairing and read numeric step fields
- *(soundboard)* Report device failures and honour stops and saved volume
- *(hotkey)* Drive global hotkeys on the main thread and sync triggers live
- *(hotkey)* Drop main-thread jobs whose caller already timed out
- *(hotkey)* Keep a combo registered until the OS releases it
- *(core)* Keep a literal percent sign in argument templates
- *(vtube)* Make reset to idle deactivate active expressions
- *(vtube)* End a parameter hold on any new set or reset to idle
- *(ui)* Highlight variables in the editor by the runtime's rule
- *(ui)* Cap the script console at the newest thousand lines
- *(soundboard)* Cap every volume at the clip's own loudness
- *(overlays)* Release the audio receiver when its overlay is deleted
- *(overlays)* Route forge audio to an overlay made the receiver
- *(overlays)* Label the visual-only test as a look preview
- *(runtime)* Stop self-triggering action loops and cap foreach
- *(storage)* Clear the soundboard key bindings the app assigned itself
- *(soundboard)* Stop assigning keys to new and imported clips
- *(overlays)* Let a thousand shows wait per overlay before refusing
- *(soundboard)* Keep a replaced key until the new holder is saved
- *(ui)* Show chat authors and text in the event feed for every platform

### 📚 Documentation
- *(components)* Ship the Tabler license with the vendored icons
- *(readme)* Lead with highlights and screenshots, fold the catalogue
- *(release)* Release v0.5.4

### 🚀 Features
- *(audio)* Play speech and clips on an audio overlay page
- *(audio)* Route speech and clips to the audio overlay at boot
- *(ui)* Choose where speech and clips play from Settings
- *(server)* Count the pages connected to an overlay without a push
- *(ui)* Size, name and remember icons in the overlay icon picker
- *(soundboard)* Announce on the bus when a clip adoption settles
- *(obs)* Lock and unlock a scene item from an action
- *(obs)* Give scene and source rows their own actions
- *(ui)* Show a clip failure anywhere and settle its library badge
- *(ui)* Run scene and source rows through the quick action path
- *(obs)* Announce a source added to or removed from a scene
- *(actions)* Warn that flow control is a no-op in a concurrent action
- *(runtime)* Report a quick action's outcome so a failure can toast
- *(ui)* Back up the whole data folder and warn about a lost key
- *(vtube)* Hold an injected parameter for a chosen duration
- *(overlays)* Move audio into every overlay and add a blank look
- *(overlays)* Queue shows per overlay with sound and duration on all
- *(tts)* Speak a show's text through the overlay that shows it
- *(overlays)* Reveal a show with its speech and hold it to the end
- *(overlays)* Edit look, audio, display and receiver in the overlay pane
- *(overlays)* Switch the audio receiver live and watch show queues
- *(soundboard)* Toggle a clip in one step from outside the board
- *(soundboard)* Play a clip from its global key via a shared registry
- *(soundboard)* Capture a clip's global key in the clip editor

### 🚜 Refactor
- *(audio)* Decide the boot route composition in a pure function
- *(storage)* Open a test backend only with an explicit media root
- *(storage)* Name the chat display limit default once

### 🧪 Testing
- *(audio)* Cover the wave header and the remote sink's clip lifecycle
- *(soundboard)* Cover clip routing across local, overlay and both legs
- *(audio)* Cover route resolution, sink swapping and clip delivery
- *(audio)* Cover the connected-page count and the translated fallback
- *(emulator)* Inject any Twitch EventSub notification from a scenario
- *(tools)* Keep the overlay page probes in the repo
- *(update)* Cover the health metric that holds an update back
- *(runtime)* Hold the wait clamp to a virtual clock, not a real minute
- *(storage)* Keep every test backend inside its own media root
- *(audio)* Pin the boot route composition to one shared overlay sink
- *(overlays)* Cover the icon picker's names, sizes and favorites
- *(emulator)* Cover the four Twitch alert paths and seed a crowd soak
- *(queues)* Cover the buffer surviving a concurrency change
- *(queues)* Drop the sleeps and stale names from the scheduler tests
- *(soundboard)* Cover the bus announcement of a settled adoption
- *(obs)* Cover locking and unlocking a scene item from an action
- *(runtime)* Pin queue concurrency changes against running work
- *(obs)* Pin scene and source row actions to the connected state
- *(soundboard)* Cover clip failure toasts and settled badges
- *(ui)* Cover clickable content rows and the OBS row refresh
- *(soundboard)* Follow the refused verdict that carries no reason
- *(ui)* Cover pad claim release, in-flight row steps, scene items
- *(obs)* Cover scene item added and removed events and triggers
- *(runtime)* Pin per-execution tasks, shutdown cancel, panic isolation
- *(runtime)* Pin wait steps ending within one poll of a cancel
- *(runtime)* Pin quick action outcomes and history-first reporting
- *(ui)* Cover the quick step outcome mapping
- *(actions)* Cover the concurrent flow-control warning
- *(core)* Pin segment-boundary trigger kind matching
- *(twitch)* Pin session shutdown, held frames, revocation, 401 refresh
- *(ui)* Pin chat send queue capacity, ordering and lag reporting
- *(twitch)* Pin dropped chat message reporting and the is_sent default
- *(tts)* Pin case-insensitive replacement across multi-byte lowercase
- *(tts)* Pin paused-synthesis hold, engine timeout and replay limits
- *(audio)* Pin stop-on-drop and the pause-aware remote clip watchdog
- *(server)* Pin multi-page clip fetches, verdicts and pause holds
- *(audio)* Pin that a stop after a dropped verdict wait still revokes
- *(overlays)* Pin retained content and sent frames staying in step
- *(tts)* Pin speak waits surviving a lagged event stream
- *(obs)* Pin request deadlines, catalog-load drops and overflow resync
- *(runtime)* Pin argument binding in string and math steps
- *(runtime)* Pin conditions treating argument text as data
- *(runtime)* Pin run action honouring random and concurrent targets
- *(runtime)* Pin out-of-range inputs failing without a panic
- *(storage)* Pin atomic global, user variable and enabled-flag writes
- *(runtime)* Pin wait-until ignoring condition text from arguments
- *(server)* Pin live token policy, path, host and resource guards
- *(overlays)* Pin live-page revoke on overlay delete
- *(server)* Follow the per-host permit in the listener fixture
- *(server)* Pin the per-IP cap and pre-auth window on silent sockets
- *(ui)* Follow the incremental viewer summaries in the drawer tests
- *(ui)* Pin the chat feed cap, change-only updates and task teardown
- *(storage)* Pin key-loss recovery and the decryption error mapping
- *(vtube)* Pin error replies, request deadlines and session liveness
- *(soundboard)* Pin device failures, early stops and saved volume
- *(hotkey)* Pin canonical combos, main-thread jobs and trigger sync
- *(hotkey)* Pin live trigger sync and rebind ordering
- *(core)* Pin literal-percent handling in argument templates
- *(vtube)* Cover reset to idle, parameter holds and the auth deadline
- *(overlays)* Cover the base audio transport and the blank migration
- *(soundboard)* Pin the unity volume ceiling and its persistence
- *(overlays)* Cover the show queue and the base sound and duration
- *(tts)* Cover show speech targeting, holds and terminal outcomes
- *(overlays)* Cover the show and speech join on the page and in forge
- *(overlays)* Cover live receiver switch, show-queue watch and look carry
- *(runtime)* Cover the causation-depth loop guard and foreach cap
- *(hotkey)* Cover shared trigger and clip hotkey registration
- *(soundboard)* Cover the one-step clip toggle
- *(soundboard)* Cover clip key capture, conflicts and key badges
- *(ui)* Cover event feed chat summary with real platform payloads

## [0.5.3] - 2026-09-23
### ⚙️ Miscellaneous Tasks
- *(deps)* Bump taiki-e/install-action from 2.87.11 to 2.87.15 (#74)
- Release

### ⚡ Performance
- *(server)* Let browsers cache content-named overlay media for good

### 🐛 Bug Fixes
- *(audio)* Carry every route's reason when all playback routes fail
- *(overlay)* Send overlay content as plain values
- *(overlay)* Write builtin defaults against declared trigger variables
- *(ui)* Commit a form field when it loses focus, not only on enter
- *(twitch)* Declare the shield mode moderator variables once
- *(audio)* Switch the speech output device live, report a failed one
- *(obs)* Publish connection state changes, retire client on reconnect
- *(vtube)* Publish connection state changes to every status surface
- *(soundboard)* Copy clips into the managed media library
- *(soundboard)* Keep why a clip was refused and adopt it on demand
- *(ui)* Badge clips outside the media library and copy them on demand
- *(storage)* Bound media reads by kind and normalize the claimed type
- *(server)* Serve every accepted media format with its own media type
- *(ui)* Drop a late icon import answer after the user picked another
- *(ui)* Tell apart a preview tab from a browser source after Send test

### 📚 Documentation
- *(release)* Release v0.5.3

### 🚀 Features
- *(server)* Serve single-use audio clips and take a playback verdict
- *(overlay)* Give overlays a canvas size and a self-previewing page
- *(ui)* Preview overlays on a true-size canvas with a scale toggle
- *(ui)* Open on a chosen screen from the command line
- *(overlay)* Play forge audio through a visual-less overlay kind
- *(overlay)* Size an overlay element in real canvas pixels
- *(ui)* Draw the overlay preview at the element size the page renders
- *(ui)* Let an optional number field return to auto
- *(core)* Declare a canonical trigger variable vocabulary
- *(twitch)* Publish canonical actor and text variables on triggers
- *(storage)* Keep imported media in a content-addressed library
- *(overlay)* Resolve a soundboard clip reference into overlay media
- *(ui)* Pick an overlay sound from the soundboard library
- *(overlay)* Let an alert carry a curated or imported icon
- *(ui)* Pick an overlay icon from a grid and preview the page's icon
- *(youtube)* Declare the canonical variable vocabulary on triggers
- *(kick)* Declare the canonical variable vocabulary on every trigger
- *(ui)* Give every alias of a trigger variable one value in a test run
- *(overlay)* Suggest alert wording from a trigger's declared variables
- *(runtime)* Wire an overlay to an event as action, trigger and queue
- *(ui)* Show an overlay on an event from the overlays screen
- *(server)* Count an overlay preview tab apart from a browser source
- *(ui)* Offer the release page once when a newer version is published

### 🚜 Refactor
- *(audio)* Build the speech sink via a factory, expose outcomes
- *(runtime)* Derive which actions and triggers feed an overlay
- *(ui)* Read overlay targets through the shared step traversal
- *(overlay)* Sample content from the feeding trigger's variables
- *(ui)* Decide OBS output activity over the metric slice

### 🧪 Testing
- *(server)* Cover audio clip capabilities, budget and verdicts
- *(audio)* Carry a start refusal into a mixed route failure
- *(overlay)* Pin the content frame to plain values on the wire
- *(emulator)* Drive overlay content through a live forge page
- *(overlay)* Cover the canvas size, style guards and the page preview
- *(overlay)* Pin builtin defaults to the variables triggers declare
- *(overlay)* Pin the audio kind contract and its silent page
- *(overlay)* Pin element sizing, text scale and the page size contract
- *(ui)* Cover blur commits, optional number fields and element size
- *(core)* Cover the canonical trigger vocabulary and its conformance
- *(twitch)* Cover canonical actor and text variables on key triggers
- *(emulator)* Assert the alert wording renders the display name
- *(obs)* Cover the connection state table and the reconnect handover
- *(audio)* Cover the live speech route and the honest device failure
- *(vtube)* Cover the shared connection feed and cancellable connect
- *(audio)* Cover live sink swaps and a device dying mid-utterance
- *(soundboard)* Fold the duplicate player suites into in-crate tests
- *(media)* Cover the managed blob layer and lazy clip adoption
- *(obs)* Bound the retired-client handshake so a lost race fails
- *(media)* Cover the refusal memo, adoption verdicts and bounded read
- *(overlay)* Cover the generated media namespace and its media types
- *(ui)* Cover the overlay sound picker, adoption race and messages
- *(overlay)* Cover the icon choice from the curated roster to the page
- *(overlay)* Cover the icon choice, icon grid and the alert preview
- *(i18n)* Guard every tr! call site against its message's arguments
- *(runtime)* Point the in-memory backends at a temporary media root
- *(overlay)* Cover the icon import guard and the accent tint fallback
- *(youtube)* Cover the canonical actor blocks and the three wire gaps
- *(kick)* Cover the canonical actor blocks and the four wire gaps
- *(actions)* Pin one value per canonical slot across trigger aliases
- *(actions)* Cover the shared overlay.send traversal and its feeds
- *(overlay)* Cover event-wiring suggestions and the trigger-fed sample
- *(overlay)* Cover the event-wiring plan and its single write path
- *(overlay)* Cover the event-wiring plan, stages and scheduler handoff
- *(overlay)* Cover the preview-tab connection class and its count
- *(updates)* Cover version parsing, ordering and the notice decision
- *(overlay)* Expect the imported icon path the way the host joins it

## [0.5.2] - 2026-09-20
### Deps
- *(build)* Bump dependencies

### ⚙️ Miscellaneous Tasks
- *(deps)* Bump actions-rust-lang/setup-rust-toolchain from 1 to 2 (#67)
- *(deps)* Bump taiki-e/install-action from 2.87.5 to 2.87.11 (#68)
- Release

### 🐛 Bug Fixes
- *(twitch)* Keep subscriptions and the old socket across a session reconnect
- *(twitch)* Reset chat backoff on a healthy session and drain the retired socket
- *(twitch)* Retire an eventsub session that subscribed to no topic
- *(core)* Keep evaluating triggers after the bus subscription lags
- *(server)* Accept a page served at the address the browser dialled
- *(ui)* Maximize the window on a title bar double-click
- *(ui)* Address a browser source by a host another machine can dial
- *(server)* Report run state per generation and start from a stopped handle
- *(server)* Log a refused websocket origin and require a numeric host port
- *(ui)* Apply websocket server settings to the live server at once
- *(ui)* Keep settings controls reachable in a narrow window
- *(ui)* Keep typed origins on navigation and let only the toggle start the server
- *(obs)* Judge frame lag on the frames skipped since the last poll
- *(server)* Refuse to restart a server that settings switched off
- *(ui)* Keep a switched-off server quiet and point the console at its switch

### 📚 Documentation
- *(emulator)* Describe running scenarios, exit codes and the game guard
- *(release)* Release v0.5.2

### 🚀 Features
- *(platform)* Resolve loopback-only platform endpoint overrides
- *(twitch)* Route Helix, EventSub and socket through endpoint overrides
- *(audio)* Compose playback routes with a completion-bearing fan-out

### 🚜 Refactor
- *(twitch)* Name eventsub status codes and drop restating comments
- *(youtube)* Name http status codes and protocol constants
- *(tts)* Name http status codes and provider sample rates
- *(kick)* Name http status codes and protocol constants
- *(platform)* Share status and retry constants across platform crates
- *(ui)* Separate server control decisions from their rendering

### 🛠️ Build
- *(release)* Pass platform secrets to the build matrix and fail on empty ids

### 🧪 Testing
- *(tts)* Wait out the language-detector rebuild on a deadline
- *(platform)* Cover loopback-only endpoint override refusals
- *(twitch)* Route session and helix tests through loopback endpoints
- *(emulator)* Add nested workspace with authenticated control client
- *(emulator)* Seed a bootable forge data directory from fixtures
- *(emulator)* Add fake Twitch EventSub socket and Helix endpoints
- *(emulator)* Supervise the forge binary with a fail-closed game guard
- *(emulator)* Define and validate scenario files with a step vocabulary
- *(emulator)* Run scenarios end to end and assess expectations
- *(emulator)* Render run outcomes as markdown and json bug reports
- *(emulator)* Match scenario expectations to the events forge publishes
- *(emulator)* Pin that a session reconnect must not re-create subscriptions
- *(twitch)* Cover the eventsub session reconnect handoff
- *(twitch)* Cover the backoff reset and the predecessor drain at switchover
- *(twitch)* Drop helper docs that restate their names
- *(twitch)* Cover the zero-live-topic session and its growing backoff
- *(core)* Pin that a bus lag never retires a long-lived consumer
- *(server)* Cover same-origin acceptance against rebinding and cswsh
- *(ui)* Cover routable overlay origins and browser-source selection
- *(server)* Cover run-state generations, stopped handles and refused origins
- *(ui)* Cover the overlay root scan
- *(obs)* Cover per-poll frame-lag verdicts
- *(ui)* Cover origin persistence on view release and restart queueing
- *(ui)* Cover server restart, bind state and overlay delivery decisions
- *(emulator)* Allow launching over a running game behind a flag
- *(server)* Cover restart refusal when settings switch the server off
- *(ui)* Cover quiet restart refusal and share the stopped-server fixture
- *(audio)* Cover fan-out completion, routes and clip redaction

## [0.5.1] - 2026-09-09
### ⚙️ Miscellaneous Tasks
- *(deps)* Bump taiki-e/install-action from 2 to 2.85.5 (#52)
- *(deps)* Bump gpui_platform from v1.12.1 to v1.14.2 (#56)
- *(deps)* Bump open from 5.4.0 to 5.4.1 (#57)
- *(deps)* Bump base64 from 0.23.0 to 0.23.1 (#58)
- *(deps)* Bump time from 0.3.54 to 0.3.55 (#59)
- *(deps)* Bump gpui from v1.12.1 to v1.14.2 (#60)
- *(deps)* Bump taiki-e/install-action from 2.85.5 to 2.87.0 (#63)
- *(deps)* Bump gpui to v1.17.2 and drop vendored coremidi
- *(deps)* Bump taiki-e/install-action from 2.87.0 to 2.87.5 (#64)
- *(deps)* Bump gpui_platform from v1.17.2 to v1.18.1 (#65)
- *(deps)* Bump gpui from v1.17.2 to v1.18.1 (#66)
- Release

### ⚡ Performance
- *(ui)* Cap repeat animation frame rates and sync pulse dots

### 🐛 Bug Fixes
- *(kick)* Carry pusher identity badges in the unified chat envelope
- *(core)* Record one trigger decision per chat event and instance
- *(twitch)* Keep seeded phases when helix returns an unreadable body
- *(runtime)* Drain buffered events before the trigger evaluator exits
- *(scripts)* Name the offending field in non-finite float errors
- *(diagnostics)* Scrub colored, quoted and rescrubbed credential lines
- *(diagnostics)* Cap the decoder demotion at the selected log level
- *(core)* Stop disclosing the moderation reason in the event trail
- *(twitch)* Report token-refresh failure shape instead of the response body
- *(youtube)* Sanitize error text in chat poller and lookup sub-actions
- *(diagnostics)* Keep bundle slicing on char bounds and drop log paths
- *(core)* Drop interpolated values from sub-action failure text

### 📚 Documentation
- *(release)* Release v0.5.1

### 🚀 Features
- *(core)* Resolve chat badges into an ordered permission ladder
- *(storage)* Persist a permission rung on every trigger instance
- *(core)* Declare chat-sourced trigger kinds on the descriptor
- *(core)* Gate chat triggers on permission rung before cooldown
- *(core)* Bound the cooldown map with pruning and a capacity cap
- *(ui)* Edit the permission rung on chat trigger instances
- *(ui)* Show the permission rung suffix on action editor trigger cards
- *(script)* Accept caller contracts and expose engine reserved names
- *(scripts)* Edit the script contract in the signature panel
- *(scripts)* Gate script health on rhai compilation
- *(platforms)* Carry entity liveness on quick action descriptors
- *(twitch)* Track poll, prediction and raid liveness for quick actions
- *(ui)* Show live availability on quick action cards
- *(hotkey)* Emit release edges for held global hotkeys
- *(hotkeys)* Bind press and release halves with a hold ceiling
- *(storage)* Persist the language-aware voice toggle
- *(tts)* Detect message language among installed voice locales
- *(tts)* Match voices to a detected language by locale
- *(tts)* Narrow voice resolution to the detected message language
- *(tts)* Let the language preset be enabled from the filters modal
- *(core)* Convert plain JSON values into variants
- *(scripts)* Accept array, object and datetime test-run inputs
- *(diagnostics)* Scrub secrets from logs behind a reloadable filter
- *(core)* Redact viewer text and identity from debug rendering
- *(storage)* Persist the diagnostics log level setting
- *(diagnostics)* Switch the log level live from settings
- *(core)* Mirror every bus event into the debug log trail
- *(core)* Log evaluator verdicts and gate command text at trace
- *(twitch)* Retier logs by frequency and strip identity from fields
- *(kick)* Log connection lifecycle and strip bodies from error trails
- *(diagnostics)* Add disclosure vocabularies for the export bundle
- *(storage)* Read the newest runs across all actions and builtins
- *(diagnostics)* Export a sectioned bundle with a disclosure preview
- *(diagnostics)* Retain fourteen daily log files at rotation

### 🚜 Refactor
- *(scripts)* Source the contract from the persisted record
- *(tts)* Drop the dead output preset disabled shim

### 🧪 Testing
- *(triggers)* Cover permission rung gating cooldown bounds and kick badges
- *(triggers)* Pin one trigger decision per chat event and instance
- *(script)* Cover inert annotation line detection
- *(twitch)* Cover poll, prediction and raid liveness tracking
- *(platforms)* Cover quick action runnability and descriptor reload gating
- *(hotkey)* Cover hold machinery, un-sticking and the release trigger
- *(hotkeys)* Cover binding pair grouping, edge conflicts and the hold ceiling
- *(runtime)* Cover trigger evaluator backlog drain on shutdown
- *(tts)* Cover language detection, locale matching and voice narrowing
- *(overlay)* Gate the unix-only symlink import to unix builds
- *(scripts)* Cover plain-json variants and test-run modal inputs
- *(diagnostics)* Cover the log scrubber vocabulary and line buffering
- *(core)* Cover debug redaction of chat, variant and telemetry types
- *(diagnostics)* Cover the persisted log level and filter composition
- *(core)* Cover the event log projection's redaction contract
- *(core)* Cover evaluator decision logging and the command carve-out
- *(twitch)* Pin log hygiene on ws errors, chat send and token refresh
- *(vtube)* Dial a non-ephemeral port so the refused-connect probe cannot race
- *(kick)* Pin log hygiene on pusher errors, channel info and polls
- *(youtube)* Pin error-text redaction in poller, lookups and logs
- *(runtime)* Floor callsite interest so log captures cannot miss
- *(diagnostics)* Cover disclosure vocabularies, history and the bundle
- *(core)* Pin shape-only failure text and the script log target

## [0.5.0] - 2026-08-03
### ⚙️ Miscellaneous Tasks
- Release

### 🐛 Bug Fixes
- *(obs)* Reject empty name strings at config validation time
- *(obs)* Trim whitespace when validating get_input_settings source
- *(twitch)* Label automod terms output as term IDs
- *(ui)* Validate quick action integer input instead of coercing
- *(ui)* Cancel the pending loopback wait when a connect flow resets
- *(tts)* Separate voice gate hold from manual queue pause
- *(tts)* Broadcast the pending queue order on every queue change
- *(ui)* Mirror the real speak queue order in the up next list
- *(ui)* Drop the fabricated recent releases card from settings
- *(ui)* Surface queue mode and free failures instead of lying

### 📚 Documentation
- *(storage)* Note stats summary excludes quick action runs
- *(release)* Release v0.5.0

### 🚀 Features
- *(server)* Mark replayed events in the WS push envelope
- *(twitch)* Surface automod v2 hold reason and blocked terms
- *(kick)* Emit numeric trigger fields as integers
- *(builtin)* Add numeric quick action fields with bounds
- *(storage)* Query quick action runs and exclude them from stats
- *(ui)* Surface quick action run history on integration detail
- *(ui)* Keep an in-memory tail of recent runtime logs
- *(ui)* Rebuild diagnostics settings as a live logs pane
- *(tts)* Add mic input devices and a voice gate level monitor
- *(tts)* Gate the speak queue on live microphone input
- *(tts)* Reorder pending speak queue items by request id
- *(ui)* Drag queue rows to reorder pending tts messages
- *(tts)* Cap spoken audio at a configurable max duration
- *(ui)* Add the cut off after n seconds tts output preset
- *(ui)* Pick tts voices from an engine-dependent dropdown
- *(queues)* Govern each queue with processing and intake modes
- *(ui)* Control queue modes with pause drain hold and free presets

### 🚜 Refactor
- *(ui)* Extract the connect flow into its own view-entity
- *(ui)* Extract run history modal into a reusable view entity

### 🛠️ Build
- *(audit)* Fall back to the cached advisory db when fetch fails

### 🧪 Testing
- *(server)* Pin the replay flag in the push envelope
- *(obs)* Table-drive required string field validation
- *(youtube)* Name the starved-poller failure in the drain helper
- *(obs)* Cover get_input_settings in the required string table
- *(twitch)* Cover automod v2 blocked-term payloads
- *(kick)* Pin integer trigger fields against their schemas
- *(builtin)* Marshal integer quick action values
- *(ui)* Cover quick action integer field validation
- *(storage)* Cover quick action history queries and stats exclusion
- *(ui)* Cover log tail capture and log archive maintenance
- *(tts)* Cover voice gate settings, input picker and config mapping
- *(tts)* Cover voice gate hold split from manual pause
- *(tts)* Cover pending speak queue reordering
- *(tts)* Cover speak queue order projection from queue changed events
- *(tts)* Cover the spoken audio duration cap end to end
- *(ui)* Cover the engine-dependent voice dropdown
- *(queues)* Cover processing and intake axes end to end

## [0.4.2] - 2026-07-29
### ⚙️ Miscellaneous Tasks
- Release

### 🐛 Bug Fixes
- *(discord)* Honest reset hint, storage-only name registry
- *(discord)* Surface missing-webhook failures in health and posts
- *(ui)* Drive the console run state from the live watch
- *(server)* Persist run state without receivers, dedupe row keys
- *(storage)* Strip serde from overlay secrets, make save update-only
- *(core)* Reject a symlinked staging path in the materializer
- *(server)* Reject a malformed origin instead of treating it as absent
- *(core)* Ground overlay template defaults in real payload keys
- *(ui)* Rematerialize overlays after the root moves
- *(ui)* Write the overlay source before claiming the override
- *(server)* Type the resolved entry document, not the request path
- *(server)* Key the enabled gate off the canonical overlay path
- *(ui)* Drop the stale overlay token row from websocket settings

### 📚 Documentation
- *(storage)* Describe overlay save as update-only
- *(readme)* Describe the overlay designer and send step
- *(release)* Release v0.4.2

### 🚀 Features
- *(ui)* Rebuild the discord screen on honest webhook data
- *(server)* Kick a single websocket client by identity
- *(ui)* Reshape the server console to the design canon
- *(server)* Expose live run state on the handle
- *(storage)* Add the overlay definition record and repo
- *(core)* Add the overlay domain crate with three kind descriptors
- *(core)* Add overlay page assets, config document and materializer
- *(server)* Gate the ws handshake on a derived origin allowlist
- *(ui)* Let settings add extra ws origins for lan clients
- *(ui)* Add the overlays registry screen
- *(core)* Ship the overlay client runtime into the shared subtree
- *(core)* Wire overlay materialization, reload and test fire
- *(ui)* Add the schema-driven overlay property panel
- *(ui)* Render the native overlay preview with send test
- *(ui)* Add the overlay code editor with override and revert
- *(server)* Resolve overlay directories to index, gate disabled
- *(core)* Resolve dotted template paths into nested values
- *(storage)* Persist retained overlay content
- *(core)* Give overlay kinds dispositions and sectioned fields
- *(core)* Drive overlay pages by pushed content only
- *(core)* Let descriptors refine their field set by a sibling key
- *(server)* Identify overlay connections and address their frames
- *(core)* Address overlay delivery, retain and replay content
- *(core)* Add the show overlay sub-action
- *(ui)* Render overlay content fields in the show overlay step
- *(overlay)* Add chat and goal overlay kinds
- *(ui)* Drive overlay panel sections and previews from descriptors
- *(ui)* Warn when a concurrent queue feeds an ordered overlay
- *(server)* Make the overlay enabled toggle a live kill switch

### 🚜 Refactor
- *(server)* Retire the dead overlay gate and count deliveries
- *(core)* Rename the show overlay step to send to overlay

### 🧪 Testing
- *(discord)* Cover webhook storage, health projection and action joins
- *(server)* Cover client kick and the live run-state watch
- *(storage)* Cover overlay identity minting and credential handling
- *(overlay)* Cover kind descriptors, validation and update-only save
- *(overlay)* Cover materialization, config document and page assets
- *(server)* Probe overlay traversal and credential-echo baseline
- *(server)* Pin the ws origin allowlist derivation and handshake gate
- *(overlay)* Pin the reserved subtree as generator territory
- *(overlays)* Cover registry screen helpers and the runtime contract
- *(core)* Collapse interpolation singletons, pin template parity
- *(overlays)* Cover service materialization, reload and test fire
- *(overlays)* Share the unsafe identity table across confinement
- *(overlays)* Cover source confinement, preview and accent parity
- *(server)* Cover overlay index resolution and the enabled gate
- *(overlays)* Reorient suites to the pure push contract
- *(overlays)* Carry the credential field through fixtures
- *(overlays)* Re-aim the service suite at addressed frames
- *(overlay)* Cover all builtin kinds and dotted sample tokens
- *(overlay)* Cover retention, replay and the show funnel
- *(server)* Cover overlay delivery counting and credential auth
- *(overlay)* Cover the disable revoke path

## [0.4.1] - 2026-07-28
### ⚙️ Miscellaneous Tasks
- Release

### 🐛 Bug Fixes
- *(hotkey)* Honest reconnect, disable ack and enable idempotency
- *(hotkey)* Expose header actions, bound acks, reload after failure
- *(ui)* Carry the edited binding id through capture, name the holder
- *(ui)* Confirm before deleting a hotkey binding
- *(ui)* Defer the owner unbind until the app modal saves

### 🚀 Features
- *(hotkey)* Add engine disable with a portal delivery gate
- *(ui)* Rebuild the hotkeys screen to the design canon
- *(ui)* Add app-scope shortcut rows to the hotkeys screen
- *(ui)* Remove the duplicate settings hotkeys section
- *(ui)* Per-row toggles and an edit modal on every hotkey row
- *(ui)* App-row unbind and the add bar below the whole list

### 🧪 Testing
- *(hotkey)* Cover the engine disable gate and prune mock-only tests
- *(hotkey)* Pin acked disable, idempotent transitions, enable failures
- *(hotkey)* Pin the header action that reverses the engine state
- *(hotkey)* Cover combo capture, binding load and relink paths
- *(hotkey)* Collapse trigger match cases and drop the filter tautology
- *(hotkeys)* Pin the edit-capture exclusion and placeholder parity
- *(shortcuts)* Cover override verdicts, chord caps and roster wiring
- *(i18n)* Pin that every tr! key resolves in the catalog
- *(shortcuts)* Cover per-row toggles, pruning and legacy migration

## [0.4.0] - 2026-07-28
### ⚙️ Miscellaneous Tasks
- Release

### 🐛 Bug Fixes
- *(midi)* Exit on closed control channel, skip empty device filter
- *(ui)* Keep known devices on read failure, rename edited mapping
- *(ui)* Sync the midi toggle and surface hidden empty states
- *(ui)* Inset the pad playback bar inside the card rounding
- *(ui)* Make midi learn exitable and filter mappings by device
- *(ui)* Size the dropdown menu to the design canon
- *(ui)* Show a dash when a pad duration is unknown

### 📚 Documentation
- *(release)* Release v0.4.0

### 🚀 Features
- *(midi)* Add engine control, device filter and input monitor feed
- *(ui)* Rebuild the midi screen to the design canon
- *(ui)* Add midi learn capture and the mapping modal
- *(ui)* Add pad hover, elapsed timer and a loop toggle

### 🚜 Refactor
- *(ui)* Extract pure midi device selection helpers

### 🧪 Testing
- *(midi)* Cover engine control, device filter and monitor feed
- *(midi)* Cover signal model, mapping persistence, device filter
- *(midi)* Fix the mock input handle drop and cover disable teardown
- *(soundboard)* Cover the pad time readout and total resolution
- *(midi)* Cover device selection and mapping visibility helpers

## [0.3.5] - 2026-07-28
### ⚙️ Miscellaneous Tasks
- *(deps)* Bump base64 from 0.22.1 to 0.23.0 (#48)
- *(deps)* Bump tokio-stream from 0.1.18 to 0.1.19 (#49)
- *(deps)* Bump gpui_platform from v1.11.3 to v1.12.1 (#50)
- *(deps)* Bump gpui from v1.11.3 to v1.12.1 (#51)
- *(deps)* Cleanup and bump cargo libs
- Release

### 🐛 Bug Fixes
- *(ui)* Sign out and return to the connect screen on disconnect
- *(ui)* Resolve integration screens from a live builtin registry
- *(ui)* Show the platform hero on youtube and kick auth screens
- *(ui)* Drop the eyebrow and sign-in heading from auth screens
- *(ui)* Show honest empty state instead of the fake placeholder

### 📚 Documentation
- *(release)* Release v0.3.5

### 🚀 Features
- *(vtube)* Add probe, stored endpoint, auth wait and reconnect flag
- *(vtube)* Add a guided connect screen with no-restart install
- *(vtube)* Add item, tint, physics and model scale sub-actions
- *(vtube)* Rebuild the connected surface to the design canon

### 🧪 Testing
- *(vtube)* Cover probe, retry flag and endpoint credentials
- *(vtube)* Extend sink doubles for the new item and model methods
- *(vtube)* Cover the redesigned surface and reconnect paths

## [0.3.4] - 2026-07-27
### ⚙️ Miscellaneous Tasks
- Release

### 🐛 Bug Fixes
- *(obs)* Classify macOS camera inputs by their av_capture kind
- *(obs)* Stop holding the client lock across request awaits
- *(obs)* Classify the 4009 close frame as an auth rejection
- *(ui)* Validate the OBS connection before storing credentials
- *(obs)* Merge catalog reconciliation against the live map
- *(obs)* Heal missed scene events after the fetch window
- *(ui)* Translate picker labels on the UI thread
- *(twitch)* Report rejected refresh accurately in the chat stop log

### 📚 Documentation
- *(release)* Release v0.3.4

### 🚀 Features
- *(obs)* Add screen-roster runners for filters, media, and profiles
- *(obs)* Tint source-state icons and resolve transition, profile, and collection pickers
- *(obs)* Rebuild the connected surface with live stats and the full roster
- *(ui)* Add the typography, browser, and movie glyphs
- *(ui)* Gate quick-action runs on required fields being filled
- *(obs)* Add connection probe and gated auto-reconnect flag
- *(obs)* Add the connection setup screen with live no-restart install
- *(obs)* Open connection settings from the connected header
- *(obs)* Pin the scene and source panels with virtualized tinted rows
- *(obs)* Preselect the live scene and no-op same-scene switches
- *(obs)* Track scene and source changes live in the catalog
- *(obs)* Reflect connection loss and reconnects on the open screen
- *(ui)* Register the missing quick-action glyphs
- *(ui)* Align the panel headers, type scale, and row padding to design
- *(app)* Allow overriding the data directory via FORGE_DATA_DIR
- *(app)* Refuse to start a second instance on the same data directory

### 🧪 Testing
- *(obs)* Cover the screen-roster runners, the action roster, and the live health surface
- *(obs)* Cover the connection probe and the auto-reconnect flag
- *(obs)* Cover the handshake close-frame classification
- *(builtin)* Cover list icon tints and pinned visible rows
- *(obs)* Cover the live catalog, scene no-op guard, and state ordering
- *(obs)* Cover scene-item kind inheritance across scenes
- *(obs)* Pin the reconciliation merge policy and the studio-mode preview clear
- *(platform-core)* Cover per-side header options on two-column lists

## [0.3.3] - 2026-07-25
### ⚙️ Miscellaneous Tasks
- Release

### 🐛 Bug Fixes
- *(platforms)* Bound OAuth token requests with connect and request timeouts
- *(kick)* Send the client secret on token exchange and refresh
- *(kick)* Replace the dead Pusher app key and surface close reasons
- *(kick)* Read the live flag from the nested stream object
- *(kick)* Log close codes in the chat reconnect loop
- *(kick)* Share the boot stack with the in-session installer
- *(platforms)* Single-flight OAuth token refresh across concurrent callers

### 🚀 Features
- *(kick)* Connect chat live right after in-session authorization
- *(kick)* Bind the OAuth callback to a fixed loopback port
- *(kick)* Register runners and resolve identity without boot credentials
- *(kick)* Add lookup runners and bot-mode chat sending
- *(kick)* Rebuild the connected surface with the full action roster
- *(kick)* Install the live bundle right after in-session authorization

### 🚜 Refactor
- *(kick)* Poll viewers through the official channels API
- *(kick)* Reuse the channel poll for viewer reports

### 🧪 Testing
- *(kick)* Cover the fixed callback port and the official viewer poll
- *(kick)* Cover bot-mode sending, lookups, frame health, and the action roster

## [0.3.2] - 2026-07-25
### ⚙️ Miscellaneous Tasks
- Release

### 🐛 Bug Fixes
- *(ui)* Size the oauth footer buttons to the design button specs
- *(platforms)* Show zero viewers with an immediate delta hint
- *(ci)* Scope release notes to the nearest ancestor tag
- *(ui)* Subscribe the event bridge before seeding connectivity

### 📚 Documentation
- *(release)* Release v0.3.2

### 🚀 Features
- *(ui)* Rebuild the oauth connect screen on the stepped design flow
- *(ui)* Add the category glyph
- *(youtube)* Align the connected page with the design surface
- *(youtube)* Add thumbnail, ad break, poll, and lookup sub-actions
- *(youtube)* Complete the quick-action roster and handle identity
- *(ui)* Add the user and video glyphs

### 🧪 Testing
- *(youtube)* Pin connected-page roster, metrics, and identity
- *(youtube)* Pin zero viewers when absent
- *(youtube)* Adapt pins to the full roster and channel handle
- *(youtube)* Cover thumbnail, ad break, poll, and lookup sub-actions
- *(vtube)* Poll for disconnect events instead of fixed sleeps

## [0.3.1] - 2026-07-24
### ⚙️ Miscellaneous Tasks
- Release

### ⚡ Performance
- *(ui)* Virtualize the scopes and subscription panels

### 🐛 Bug Fixes
- *(ui)* Rebuild platform connect screen around the real PKCE flow
- *(ui)* Route twitch connect through the shared oauth screen
- *(ui)* Preview the real authorize endpoint before the flow starts
- *(ui)* Surface twitch device start failures with the real error
- *(ui)* Hide device code cards until a code exists
- *(twitch)* Drop the nonexistent user manage broadcast scope
- *(twitch)* Repair rejected eventsub subscription conditions
- *(twitch)* Adopt automod v2 subscriptions and wire mapping
- *(ui)* Align the twitch detail page with the design review
- *(ui)* Size separator strips with a shared visible hairline token
- *(ui)* Match the platform hero type scale to the design
- *(ui)* Match twitch detail metrics to the design pixel scale
- *(ui)* Style hero and quick-action buttons as design ghost buttons
- *(twitch)* Make disconnect idempotent and correct the scope-loss hint
- *(ui)* Surface the twitch re-auth banner and sign out on disconnect
- *(twitch)* Create eventsub subscriptions concurrently at connect
- *(twitch)* Resubscribe with a freshly refreshed token on reconnect
- *(twitch)* Route scope-denied eventsub responses to re-auth
- *(ui)* Drop the session clock from the platform hero
- *(twitch)* Always show the broadcaster tier badge
- *(twitch)* Refresh the token countdown after a manual token refresh
- *(ui)* Even the quick-actions grid and match button height to design
- *(ui)* Compact the quick-actions filter input to design height
- *(ui)* Contain wheel scrolling inside overflowing detail panels
- *(ui)* Merge quick-action values through the contract and name the toast
- *(ui)* Render thin borders at one pixel and retire hairline
- *(ui)* Anchor the quick-action modal overlay to the full window
- *(twitch)* Deliver chat send requests through a live bridge

### 🚀 Features
- *(ui)* Unify integration hero strips behind one kit component
- *(twitch)* Switch authentication to the device authorization grant
- *(ui)* Present the twitch device code connect screen
- *(twitch)* Gate quick actions by broadcaster tier
- *(ui)* Redesign the twitch detail page
- *(twitch)* Expand quick actions into the designed grouped roster
- *(ui)* Render quick actions and section headers with real glyphs
- *(ui)* Lead quick-action group headers with the design icons
- *(twitch)* Report real helix usage on the api calls card
- *(platforms)* Add a parameter field contract to quick actions
- *(ui)* Collect quick-action parameters in a run modal
- *(twitch)* Describe quick-action parameters for the modal
- *(core)* Persist quick-action runs in the execution history
- *(script)* Target or broadcast chat sends across platforms

### 🚜 Refactor
- *(twitch)* Expose an eventsub base-url seam for test harnesses

### 🧪 Testing
- *(twitch)* Pin eventsub moderator condition and hype train version
- *(twitch)* Cover grouped quick actions, eventsub status, raid labels
- *(platforms)* Pin quick-action accent serde default
- *(twitch)* Pin idempotent disconnect without a live session
- *(twitch)* Cover chat session welcome token refresh routing
- *(twitch)* Cover concurrent eventsub subscribe outcomes
- *(twitch)* Pin scope-denied 403 eventsub path to re-auth
- *(twitch)* Pin tier badge tone per level
- *(rate-limit)* Cover usage introspection and twitch api card
- *(platforms)* Cover quick-action config merge and marshaling
- *(twitch)* Pin quick-action field keys to runner config
- *(core)* Cover quick-action run history persistence
- *(chat)* Cover script targeting and cross-platform send bridge

## [0.3.0] - 2026-07-23
### ⚠️ BREAKING CHANGES
- **kick**: kick event kinds and payload keys renamed to official names
- **youtube**: youtube chat payload keys restructured into nested objects
- **twitch**: twitch event kinds gain twitch. prefix, payloads restructured
- **obs**: obs event kinds gain obs. prefix, duplicate state fields dropped
- **vtube**: vtube event kinds gain vtube. prefix, payload keys renamed
- **discord**: discord.webhook.ratelimit.hit renamed to discord.webhook.rate_limited
- **core**: global.incr and global.del replaced by verb-specific kinds
- **speak**: speak.* payload keys restructured, reasons tokenized
- **core**: action.invoked removed, quick_action.done renamed, script keys unified

### ⚙️ Miscellaneous Tasks
- Release

### 🐛 Bug Fixes
- *(youtube)* Emit stream lifecycle events on real transitions
- *(app)* Silence symphonia decoder info noise in default log filter
- *(ui)* Show queue drain feedback as an auto-dismissing toast
- *(ui)* Render the real event payload in the event inspector
- *(ui)* Show the full event envelope in the payload inspector
- *(youtube)* [**breaking**] Normalize chat payloads and revive dead deletion event
- *(runtime)* Count chat activity from all platform chat kinds
- *(vtube)* Poll expression state through the official request api
- *(hotkey)* Gate portal payload constants to linux targets

### 📚 Documentation
- *(release)* Release v0.3.0

### 🚀 Features
- *(runtime)* Run bounded graceful shutdown on app quit
- *(server)* Surface http, event and drop counters in console
- *(settings)* Expose event log retention days control
- *(settings)* Add live system font pickers for body and mono
- *(ui)* Fade in popovers, menus and toasts with shared curve
- *(app)* Close storage cleanly during graceful shutdown
- *(storage)* Migrate kick trigger kind ids to official taxonomy
- *(storage)* Migrate removed twitch guest star slot triggers

### 🚜 Refactor
- *(ui)* Promote three edit modals to child view entities
- *(ui)* Delete unreachable kit chip row and status variant
- *(storage)* Delete unreachable bundle backup subsystem
- *(twitch)* Pair chat payload field names via shared constants
- *(ui)* Promote filter, global and run modals to child entities
- *(actions)* Promote test run modal to child entity
- *(actions)* Promote sub-action edit form to child entity
- *(twitch)* Pair non-chat payload field names via constants
- *(twitch)* Finish payload field constant pairing
- *(obs)* Pair event payload field names via constants
- *(platform)* Finish payload field constant pairing
- *(obs)* Remove unused client shutdown method
- *(kick)* [**breaking**] Normalize event payloads to official taxonomy
- *(twitch)* [**breaking**] Prefix event kinds and fix EventSub payload gaps
- *(obs)* [**breaking**] Namespace event kinds and normalize payload keys
- *(vtube)* [**breaking**] Prefix event kinds and split connection reason tokens
- *(midi)* Unify port identity under one payload key
- *(hotkey)* Route payloads through constants and tokenize reason
- *(discord)* [**breaking**] Tokenize webhook failure reasons and flatten kind
- *(core)* [**breaking**] Give each globals mutation its own event kind
- *(speak)* [**breaking**] Normalize speak and playback event schemas and causality
- *(core)* [**breaking**] Finish event taxonomy causality and schema cleanup

### 🧪 Testing
- *(runtime)* Cover event bus flush drain on shutdown
- *(storage)* Cover kick kind id rename migration
- *(storage)* Cover twitch guest star trigger consolidation

## [0.3.0-beta.7] - 2026-07-22
### ⚙️ Miscellaneous Tasks
- *(toolchain)* Bump rust to 1.97.1
- *(i18n)* Drop locale keys with no remaining references
- Remove unreferenced obs and ui kit surface
- Remove unreferenced types script hotkey midi discord surface
- Remove dead twitch kick vtube and server surface
- Remove dead audio speak-queue and cloud tts surface
- Remove dead runtime bus stats and registry io surface
- *(deps)* Bump tokio from 1.53.0 to 1.53.1 (#43)
- *(deps)* Bump serde_json from 1.0.150 to 1.0.151 (#44)
- *(deps)* Bump serde from 1.0.228 to 1.0.229 (#45)
- *(deps)* Bump zbus from 5.17.0 to 5.18.0 (#46)
- *(deps)* Bump futures-core from 0.3.32 to 0.3.33 (#47)
- *(deps)* Bump versions
- Release

### ⚡ Performance
- *(desktop)* Key rows on stable ids and cache filtered projections
- *(desktop)* Drain and batch bus events before ui apply
- *(desktop)* Virtualize event feed and globals list rendering
- *(desktop)* Virtualize alias client and trigger lists
- *(desktop)* Isolate viewer-count repaints and use deque event ring
- *(ui)* Debounce slider persists and guard stale async appliers

### 🎨 Styling
- Strip comment creep from the recent tts and soundboard work
- Strip decorative banner comments
- *(workspace)* Strip narrative comments to invariant-only survivors

### 🐛 Bug Fixes
- *(actions)* Anchor test-run modal overlay to screen bounds
- *(actions)* Tolerate decorated variable names, shorten script errors
- *(actions)* Stretch history cards, summarize array outputs
- *(actions)* Capture resolved step inputs, scope script output
- *(actions)* Drop phantom last line in file read, mark empty outputs
- *(actions)* Move file write byte count into execution scope
- *(actions)* Render step health as tinted heartbeat tile
- *(actions)* Allow linking disabled triggers from add picker
- *(triggers)* Always show cooldown summary on trigger rows
- *(triggers)* Fire every action of a trigger within one event
- *(tts)* Align dashboard header and toolbar with design
- *(tts)* Pluralize engines-ready header count
- *(tts)* Match dashboard chrome to design metrics
- *(tts)* Paint ghost button icons with explicit color
- *(tts)* Surface voiceless engines and dropped requests
- *(tts)* Probe piper binary identity, report synth stderr
- *(tts)* Never auto-pick the null audio output device
- *(tts)* Report real playback progress and completion
- *(tts)* Keep speak queue responsive during playback
- *(components)* Deliver slider drags only to the origin slider
- *(tts)* Align voice aliases table with design
- *(tts)* Render live pipeline preview per design
- *(soundboard)* Use the design's exact pad glyphs
- *(audio)* Shared null-safe device pick and enumeration filter
- *(soundboard)* Probe clip duration immediately after save
- *(platform-core)* Honor rate-limit throttle wait across kick and twitch
- *(storage)* Unify bool-setting decode across all readers
- *(server)* Unify path confinement and block symlink escapes
- *(desktop)* Surface async failures and roll back failed persists
- *(components)* Route all duration and byte formatting through locale
- *(i18n)* Remove orphaned select closers left by key cleanup
- *(settings)* Source script engine limits from the engine loader
- *(desktop)* Render platform brand colors and share picker popover
- *(settings)* Persist theme and density across restarts
- *(components)* Theme-harmonize platform colors and share with nav
- *(desktop)* Route conflict confirms through kit and wire overlay escape
- *(ui)* Route platforms nav link and detail crumbs by category
- *(chat)* Nest breadcrumb under audience section
- *(scripts)* Pin sidebar width so footer button spans it reliably
- *(tts)* Keep speak-state bridge alive when event stream lags
- *(audio)* Prefer canonical output chain and fall back on sink open
- *(hotkey)* Register app id and complete portal request handshake

### 📚 Documentation
- *(ui)* Disambiguate overlay intra-doc links to the function
- *(release)* Release v0.3.0-beta.7

### 🚀 Features
- *(actions)* Add per-step continue-on-error toggle and enable menu
- *(actions)* Add live test-run modal with per-step progress
- *(actions)* Synthesize test runs from trigger schemas, add trigger picker
- *(actions)* Read file as lines, whole text, or json
- *(actions)* Gate steps on per-step run conditions
- *(actions)* Redesign edit-step modal with advanced run condition
- *(actions)* Standardize output variable fields
- *(actions)* Route stat cells to run history, tidy step rows
- *(actions)* Record trigger kind and per-step values in run history
- *(actions)* Show trigger and step values in run history modal
- *(actions)* Pretty-print run history values with json highlight
- *(actions)* Quote string values, tint variables in run history
- *(actions)* Enforce strict output variable names in step editor
- *(actions)* Declare produced scope variables on core runners
- *(actions)* Expose last per-step outcomes in action detail
- *(actions)* Badge step health from static variable analysis
- *(actions)* Split run history into rail and detail panes
- *(triggers)* Replace dual cooldowns with one value and scope flag
- *(tts)* Name piper voices from sidecar speaker map
- *(tts)* Redesign engines tab with voice previews
- *(tts)* Support disabling engines with persisted state
- *(tts)* Merge cloud engines into engines tab with live toggle
- *(tts)* Wire default voice parameter sliders end to end
- *(tts)* Match now-speaking and queue rows to design
- *(tts)* Pause and resume the playing clip mid-audio
- *(tts)* Make default voice parameters per-engine
- *(tts)* Restructure filter pipeline into design stage taxonomy
- *(tts)* Rebuild filter stages into design cards
- *(tts)* Add per-stage filter modal with full preset set
- *(tts)* Remove the triggers tab in favor of regular triggers
- *(soundboard)* Extend clips, routing, loop and builtin library
- *(soundboard)* Rebuild screen with pads, library and routing
- *(soundboard)* Drive pad state from real playback events
- *(soundboard)* Stock the builtin library with top meme sounds
- *(soundboard)* Pad edit and delete actions with live progress
- *(runtime)* Expose non-blocking drain on event subscriptions
- *(components)* Replace mocha with violet forge default theme
- *(types)* Add shared swappable-snapshot handle
- *(settings)* Expose core http allow-local toggle and drop orphans
- *(desktop)* Add keyboard navigation to picker and virtualized lists
- *(ui)* Add page_frame scaffold with header slots, pilot on home
- *(events)* Add feed search and relocate live badge to status
- *(queues)* Add search and mode filters, rename serial to sequential
- *(actions)* Add back button and hover affordance to branch trail
- *(ui)* Confirm clipboard copies with a shared toast helper

### 🚜 Refactor
- *(audio)* One shared output route for device, gain and sinks
- *(oauth)* Consolidate PKCE flow and token refresh into one engine
- *(platform-core)* Unify reconnect backoff on one full-jitter curve
- *(runtime)* Introduce runner facade for config timing and outcomes
- *(runtime)* Migrate remaining runners onto shared facade
- *(platforms)* Adopt runner facade across integration crates
- *(runtime)* Move audio runners onto shared facade
- *(desktop)* Unify list placeholders on shared empty state
- *(settings)* Promote field labels and setting row into the kit
- *(desktop)* Route pills labels and card chrome through the kit
- *(components)* Unify hash accent avatars and fix icon button
- *(desktop)* Migrate hand-rolled tables onto kit data table
- *(storage)* Route swappable handles and json settings through core
- *(types)* Canonicalize variant display and var-name peeling
- *(desktop)* Share toolbar and nav card chrome through the kit
- *(actions)* Rebuild sub-action modal on kit modal chrome
- *(soundboard)* Unify pad tiles on shared kit chrome
- *(actions)* Replace hand-rolled select dropdown with kit picker
- *(ui)* Adopt page_frame on dashboard screens
- *(ui)* Re-slot globals and triggers onto page_frame
- *(soundboard)* Dock toolbar as attached subheader chrome
- *(chat)* Pin drawer open, inline search, drop header uptime
- *(actions)* De-hoist header controls into standard subheader
- *(tts)* Re-slot header and tab bar onto page_frame
- *(settings)* Re-slot header onto page_frame
- *(scripts)* Re-slot header onto page_frame
- *(actions)* Split run-history and sub-action modals into modules
- *(ui)* Unify search state and matching on kit SearchState
- *(ui)* Promote radio rows and segmented controls to kit
- *(ui)* Unify save-state indicator and pending-confirm lifecycle
- *(ui)* Unify external-open and file-dialog plumbing
- *(ui)* Unify runtime event bridges on drain_events skeleton
- *(platform)* Unify connection state labels and atomics
- *(platform)* Unify poll dedup on shared bounded set
- *(runtime)* Adopt cancel signal for worker shutdown flags
- *(storage)* Decode rows by named struct instead of tuples
- *(storage)* Normalize reserved setting key const names
- *(ui)* Route async work through shared bridge helpers

### 🛠️ Build
- *(audit)* Fail only on real vulnerabilities, stop filing issues

### 🧪 Testing
- *(oauth)* Cover shared PKCE engine url build exchange and refresh
- *(platform-core)* Cover shared reconnect backoff curve
- *(runner)* Cover facade timing, config getters, and outcomes
- *(shared)* Cover swappable handle json settings and queue mirror
- *(types)* Pin variant display and var-name peeling contracts
- *(tts)* Pin speak-stream lag vs closed error mapping
- *(audio)* Pin output-device selection against sysdefault regression

## [0.3.0-beta.6] - 2026-07-19
### ⚠️ BREAKING CHANGES
- **actions**: random/file sub-action results no longer persist as globals
- **actions**: fields no longer resolve globals; use a Get Global step

### ⚙️ Miscellaneous Tasks
- Release

### 🐛 Bug Fixes
- *(globals)* Compact rows, icon-only export, single-line header
- *(globals)* Match delete-button hover to action rows
- *(actions)* Reveal step and trigger controls on row hover
- *(globals)* Size type pill to content so value gets a gap
- *(globals)* Unify edit and delete idle icon color
- *(widgets)* Drop modal keyboard hints, add close-button hover
- *(scripts)* Rename run to test run, reorder toolbar, space timeout
- *(scripts)* Drop test run tab, show problems only when present
- *(widgets)* Add hover to side sheet close, thin resize line to 1px
- *(events)* Add top gap between toolbar and event list
- *(globals)* Compact inline rename, commit on blur
- *(scripts)* Live signature, linked badge, drop variables-in-scope
- *(scripts)* Make code editor fill the pane borderlessly
- *(widgets)* Scroll text area with the mouse wheel while editing
- *(scripts)* Derive signature from body so new scripts show it
- *(globals)* Mono rename field, commit on click outside
- *(globals)* Mark the active inline rename field with surface and border
- *(globals)* Focus inline rename field after it renders
- *(widgets)* Unify row-name font to mono so inline edit matches
- *(actions)* Shrink description field to three rows
- *(scripts)* Keep subtitle visible during inline rename
- *(actions)* Interpolate random float bounds instead of dropping typed values
- *(actions)* Stop full picker relayout on card hover
- *(actions)* Virtualize picker card grid, restore star and plus icons
- *(actions)* Compact picker rows, sort rail, polish card chrome

### 📚 Documentation
- *(release)* Release v0.3.0-beta.6

### 🚀 Features
- *(globals)* Inspect complex values in a read-only modal
- *(globals)* Syntax-highlight json in the value inspector
- *(widgets)* Optional json syntax highlighting in text area
- *(scripts)* Rhai syntax highlighting in the code editor
- *(scripts)* Redesign library sidebar to match design
- *(scripts)* Add file bar and set breadcrumb to automation scripts
- *(scripts)* Add details panel with signature from contract
- *(widgets)* Support vertical edges in resize handle
- *(actions)* Make the action list panel resizable
- *(triggers)* Make the trigger detail panel resizable
- *(scripts)* Make list, details, and output panels resizable
- *(scripts)* Compute per-script status and linked action, show health
- *(scripts)* Group sidebar by action and standalone with status
- *(scripts)* Details type and link, open action button, problem markers
- *(scripts)* Integrate line-number gutter into the code editor
- *(storage)* Add script execution telemetry table and repo methods
- *(scripts)* Record script execution telemetry on each run
- *(scripts)* Show run stats cards in the details panel
- *(scripts)* Record test runs and refresh run stats after a run
- *(widgets)* Blink the text caret and add mono text input
- *(widgets)* Shared inline edit component, adopt it in globals
- *(actions)* Adopt inline edit component and double-click rename
- *(triggers)* Inline edit, double-click and right-click menu
- *(scripts)* Inline edit, right-click menu, drop delete button
- *(globals)* Right-click menu with rename, persist and delete
- *(storage)* Persist queue paused flag
- *(queues)* Restore paused state at scheduler startup
- *(queues)* Persist pause and add delete with reassign to default
- *(widgets)* Add trash icon, use it for queue delete
- *(actions)* Render sub-action select fields as option dropdowns
- *(actions)* Pick target global from dropdown in globals sub-actions
- *(actions)* Pick read-file path via dialog, drop assets sandbox
- *(actions)* Accept interpolated expressions for random int bounds
- *(actions)* Render textarea fields multi-line, add rhai code editor
- *(actions)* Highlight condition and expression fields, pick fire-trigger target
- *(actions)* Pick tts engine from dropdown in speak and alias sub-actions
- *(actions)* Add date-time picker for time sub-action fields
- *(actions)* Show per-step outcomes in run history modal
- *(registry)* Add declarative variable-schema surfaces for triggers and runners
- *(actions)* Add last-run execution stat, drop no-errors from 7-day errors
- *(actions)* Default execution stat to no-errors before first run
- *(actions)* [**breaking**] Produce sub-action outputs into run scope, not globals
- *(actions)* Add favorites and category rail to add-step picker
- *(actions)* Add per-step continue-on-error, skip records, done events
- *(twitch)* Declare trigger output variable schemas
- *(obs)* Declare trigger output variable schemas
- *(vtube)* Declare trigger output variable schemas
- *(kick)* Declare trigger output variable schemas
- *(midi)* Declare trigger output variable schemas
- *(platforms)* Declare youtube and hotkey trigger output schemas

### 🚜 Refactor
- *(actions)* [**breaking**] Interpolate sub-action fields from scope only

### 🧪 Testing
- *(desktop)* Cover picker favorites parse/encode persistence

## [0.3.0-beta.5] - 2026-07-18
### ⚙️ Miscellaneous Tasks
- Release

### 🐛 Bug Fixes
- *(actions)* Color the zero-error stat green
- *(components)* Match ghost button idle text to the design
- *(actions)* Light the add-row button border on hover
- *(components)* Keep grid picker cards a uniform height
- *(actions)* Match step icon glyphs and colors to the design
- *(components)* Make paired grid cards equal width
- *(actions)* Edit sub-actions in a centered modal instead of a side sheet
- *(components)* Fill grid width for equal cards and correct card hover border
- *(actions)* Give the header action buttons a uniform height
- *(components)* Anchor dropdown menus at the click position
- *(chat)* Anchor drawer and trigger row menus at the click position
- *(components)* Pin grid picker row width so cards are equal
- *(components)* Give every grid card a fixed width so lone cards match
- *(triggers)* Widen search, show filter divider, space the used column
- *(components)* Match button font and padding to the design
- *(components)* Reduce button vertical padding to match the design
- *(queues)* Show header summary, subtitle, and queue descriptions
- *(queues)* Match card layout to design with wired menu and spinners
- *(queues)* Make card and button hover feedback visible
- *(queues)* Use border hover on ghost buttons to match design
- *(queues)* Reserve description line when a queue has none
- *(queues)* Align configure modal with design, drop rename item
- *(queues)* Place esc hint inline with footer buttons
- *(queues)* Wrap concurrency slider in a bordered surface box
- *(queues)* Widen configure modal to md size to match design
- *(events)* Align feed header, toolbar icons, and row density with design
- *(events)* Chip dots, row text sizes, hover, summary and inspector overflow
- *(events)* Resolve caused-by event, add outcome tags, size chips to design
- *(triggers)* Compact row height and full-row click target

### 📚 Documentation
- *(release)* Release v0.3.0-beta.5

### 🚀 Features
- *(actions)* Surface execution stats and per-step timing on detail
- *(actions)* Humanize sub-action step summaries
- *(actions)* Add edit modal and header overflow menu
- *(actions)* Export an action to a json file
- *(actions)* Expose recent run history on the actions service
- *(actions)* Add a run-history modal for the selected action
- *(script)* Bind named-script return value to an output variable
- *(actions)* Show named-script output variable in step summary
- *(components)* Resolve file-text, dice, script, and edit icon names
- *(actions)* Open step edit on card click with category-colored icons
- *(actions)* Toggle action enabled by double-clicking the status pill
- *(actions)* Add triggers from the full kind catalog
- *(actions)* Open the action row menu via right-click
- *(actions)* Make trigger cards hover, navigate, and show the unlink icon
- *(actions)* Preselect the trigger when navigating to the registry
- *(triggers)* Enforce per-trigger global and per-user cooldowns
- *(storage)* Persist trigger cooldown columns
- *(triggers)* Edit and display trigger cooldowns
- *(actions)* Configure a sub-action before adding it
- *(actions)* Configure or reuse a trigger when adding it
- *(triggers)* Use one cooldown field with a global or per-user toggle
- *(triggers)* Add a save button to the trigger detail form
- *(triggers)* Navigate to a used-in action from the trigger detail
- *(queues)* Add editable per-queue description
- *(queues)* Replace serial toggle with concurrency slider
- *(events)* Derive outcome tags from downstream causation counts

### 🚜 Refactor
- *(actions)* Unify add and edit into one action modal

## [0.3.0-beta.4] - 2026-07-18
### ⚙️ Miscellaneous Tasks
- Release

### ⚡ Performance
- *(chat)* Memoize drawer summaries and virtualize the message list

### 🎨 Styling
- *(platform)* Trim health-bridge comments to lean rationale

### 🐛 Bug Fixes
- *(kick)* Feed BuiltinHealth::stream() with live connection deltas
- *(youtube)* Feed BuiltinHealth::stream() with live connection deltas
- *(desktop)* Render inactive sidebar icons and label builtin section
- *(desktop)* Match sidebar icons to the design for six nav items
- *(desktop)* Always show stream health and balance the home layout
- *(ui)* Give chat rows a stable id so hover survives re-render
- *(ui)* Stop chat timestamps overlapping and brighten the founder badge
- *(ui)* Match chat composer sizing and add a dynamic placeholder
- *(ui)* Thin the panel resize divider
- *(ui)* Make the chat composer a single borderless input block
- *(ui)* Keep the chat input pinned and scroll the message list
- *(chat)* Top-anchor the message list so short chats fill from the top
- *(ui)* Make the composer platform divider visible
- *(home)* Color the section header icons
- *(ci)* Install fontconfig dev library for linux builds
- *(ci)* Free macOS runner disk before packaging the dmg
- *(ci)* Stage macos dmg in a sized image to avoid hdiutil enospc

### 📚 Documentation
- *(release)* Release v0.3.0-beta.4

### 🚀 Features
- *(desktop)* Enumerate soundboard devices and tts engines live
- *(desktop)* Stream script log output to the editor console
- *(desktop)* Show live viewers and uptime in the chat header
- *(desktop)* Add a commands count to the home at-a-glance
- *(ui)* Default to Tokyo Night theme
- *(storage)* Persist chat history to a dedicated table
- *(runtime)* Drain live chat into the history store
- *(ui)* Render rich chat rows and restore history on boot
- *(ui)* Make chat history limits configurable in settings
- *(storage)* Add chat sequence id and moderation update methods
- *(runtime)* Persist chat moderation via a moderation envelope
- *(twitch)* Attach moderation envelope to delete/ban/clear events
- *(ui)* Strike through moderated messages and update live feed
- *(ui)* Redesign chat rows to single-line with right-aligned badges
- *(ui)* Add chat-log export and refine the chat chrome
- *(runtime)* Track chat viewers into the viewer store
- *(ui)* Restore the viewers drawer on the chat screen
- *(ui)* Dispatch viewer actions from the chat drawer
- *(ui)* Annotate chat event rows with the triggered action
- *(ui)* Make the viewers drawer and sidebar resizable
- *(chat)* Show viewer last-seen from their latest message
- *(chat)* Render Twitch cheers as a distinct bits event
- *(runtime)* Emit command.matched when a chat command fires
- *(chat)* Render command messages as command rows
- *(chat)* Carry Twitch reply threading via an envelope
- *(chat)* Render reply messages with a quoted parent
- *(chat)* Isolate uptime rerender and add a user moderation menu
- *(chat)* Reply to a message from the user context menu
- *(home)* Turn the stream-health icon red when offline

### 🚜 Refactor
- *(desktop)* Move oauth connect flow to its own module
- *(desktop)* Collapse home jump-card args into a spec struct

### 🛠️ Build
- *(deps)* Migrate gpui to git dependency at tag v1.11.3
- Stop caching release builds to free runner disk and cache budget

### 🧪 Testing
- *(platform)* Cover kick and youtube health-delta bridges
- *(chat-history)* Cover history repo, persistence loop, and converter
- *(chat)* Cover chat moderation storage, envelope, stream and feed
- *(chat)* Cover viewers-drawer data logic and viewer tracker
- *(chat)* Cover cheer body, command marking, and reply parsing

## [0.3.0-beta.3] - 2026-07-17
### ⚙️ Miscellaneous Tasks
- *(deps)* Bump open from 5.3.6 to 5.4.0 (#41)
- *(deps)* Bump ulid from 1.2.1 to 2.0.1 (#42)
- Release

### 🎨 Styling
- Replace em and en dashes with plain hyphens
- Replace prose em-dash escapes with hyphens

### 🐛 Bug Fixes
- *(ids)* Adapt ULID generation to the ulid 2.0 API
- *(desktop)* Run dashboard stats query on the tokio runtime
- *(deps)* Drive zbus on async-io so gpui portal usage has a reactor
- *(desktop)* Hold a tokio enter guard so pool teardown has a reactor
- *(storage)* Resurrect an archived global on set

### 📚 Documentation
- *(workspace)* Drop non-invariant doc comments
- *(readme)* Correct the fourth cloud TTS engine to Amazon Polly
- *(release)* Release v0.3.0-beta.3

### 🚀 Features
- *(storage)* Gate open on a typed schema-version mismatch
- *(desktop)* Boot the real runtime behind a two-phase boot
- *(desktop)* Feed observability topics from the live event bus
- *(desktop)* Bring up the platform integrations at boot
- *(desktop)* Wire live connection state into the integration UI
- *(desktop)* Feed the Home viewers-now cell from the live aggregate
- *(desktop)* Pull Home at-a-glance stats from the dashboard aggregate
- *(desktop)* Stream live health deltas into the integration detail
- *(desktop)* Drive integration lifecycle controls through the runtime
- *(desktop)* Dispatch integration quick actions through the action engine
- *(desktop)* Pick OBS scene and source targets for quick actions
- *(server)* Expose an in-process ServerSnapshot getter on ServerHandle
- *(desktop)* Drive the server console from a live snapshot poll
- *(desktop)* Bring up the speak pipeline at boot
- *(desktop)* Drive the TTS dashboard from the live speak queue
- *(desktop)* Drive queue console controls through the scheduler
- *(storage)* Soft-delete globals via an archive marker
- *(desktop)* Drive the globals screen from live storage CRUD
- *(storage)* Soft-delete actions and trigger instances via archive markers
- *(desktop)* Drive the actions roster from live storage CRUD
- *(desktop)* Rewrite the action editor onto live sub-action steps
- *(desktop)* Show linked trigger instances in the action editor
- *(desktop)* Fire a synthetic test event from the action editor
- *(desktop)* Drive the triggers roster from live storage CRUD
- *(desktop)* Show trigger detail with a live config editor
- *(desktop)* Create trigger instances from a kind picker
- *(desktop)* Link and unlink triggers from the action editor
- *(desktop)* Drive the queues roster from storage with live register
- *(desktop)* Drive voice aliases from storage with live hot-reload
- *(desktop)* Drive tts filters from storage with live pipeline swap
- *(desktop)* Register audio sub-action runners in the runtime
- *(desktop)* Persist tts trigger settings with live hot-swap
- *(desktop)* Store cloud tts credentials with live engine register
- *(desktop)* Drive the tts engines roster from the live registry
- *(desktop)* Write rolling file logs via a tracing subscriber
- *(components)* Add a fluent-backed localization runtime
- *(desktop)* Resolve and install the startup locale at boot
- *(desktop)* Localize the navigation sidebar labels
- *(desktop)* Localize the home, platforms, and stream apps screens
- *(desktop)* Localize the live chat and event feed screens
- *(desktop)* Localize the globals screen
- *(desktop)* Localize the queues screen
- *(desktop)* Localize the actions list screen
- *(desktop)* Localize the action editor screen
- *(desktop)* Localize the branch flow-control editor
- *(desktop)* Localize the triggers list and detail screens
- *(desktop)* Localize the trigger create screen
- *(desktop)* Localize the TTS dashboard screen
- *(desktop)* Localize the TTS engines screens
- *(desktop)* Localize the TTS triggers and voice aliases screens
- *(desktop)* Localize the TTS filters screen
- *(desktop)* Localize the soundboard and server console screens
- *(desktop)* Localize the script editor screen
- *(desktop)* Localize the integration detail renderer
- *(desktop)* Localize integration preview seed labels
- *(desktop)* Localize the boot and data-failure screens
- *(desktop)* Localize the settings frame and panes
- *(desktop)* Localize the trigger platform filter chips
- *(desktop)* Port the settings language section
- *(desktop)* Port the settings audio section
- *(desktop)* Port the settings notifications, queues, and storage panes
- *(desktop)* Port the settings scripting section
- *(desktop)* Port the settings websocket server section
- *(desktop)* Port the settings shortcuts section
- *(desktop)* Wire the global-hotkey subsystem into boot
- *(desktop)* Port the settings hotkeys section
- *(desktop)* Wire file-dialog import and export handlers
- *(desktop)* Render scripting api docs from the live catalog
- *(desktop)* Connect youtube and kick via loopback oauth
- *(desktop)* Connect twitch via device-code authorization
- *(desktop)* Play and persist soundboard clips via runtime
- *(desktop)* Run and persist scripts via the runtime

### 🚜 Refactor
- *(components)* Promote field_label to the kit
- *(components)* Let field_label take dynamic label text
- *(desktop)* Hold runtime handles in the settings view

### 🛠️ Build
- *(deps)* Bump open to 5.4
- *(deps)* Bump version to nearest compatible
- *(desktop)* Make gpui the shipped forge binary, remove iced
- *(deps)* Bump versions
- *(audit)* Ignore unreachable quick-xml advisories in the gpui stack
- *(linux)* Add libxkbcommon-x11 build and runtime deps for gpui
- Install gpui system libraries in the shared rust setup
- *(deps)* Bump ulid to 3.0.0

### 🧪 Testing
- *(storage)* Cover soft-delete archive/restore for globals/actions/triggers
- *(i18n)* Guard ftl key parity and locale formatters

## [0.3.0-beta.2] - 2026-07-13
### ⚙️ Miscellaneous Tasks
- Release

### 🐛 Bug Fixes
- *(desktop)* Route midi/hotkey/discord modules to integration detail

### 📚 Documentation
- *(release)* Release v0.3.0-beta.2

### 🚀 Features
- *(desktop)* Boot the gpui app shell with fonts, theme global, and screen router
- *(desktop)* Add the sidebar nav, footer, and title bar chrome
- *(desktop)* Add the live chat screen with a seeded message feed
- *(desktop)* Add the home dashboard screen
- *(desktop)* Add the event feed screen
- *(desktop)* Add the globals variables screen
- *(components)* Add full-width button builder
- *(desktop)* Add the settings screen
- *(desktop)* Add the platforms overview screen
- *(desktop)* Add the generic integration detail screen
- *(desktop)* Add the stream apps overview screen
- *(components)* Add explicit width override to modal
- *(desktop)* Add the soundboard screen
- *(desktop)* Add the queues screen
- *(desktop)* Add the tts screen frame and dashboard
- *(desktop)* Add the tts engines section
- *(desktop)* Add the tts voice aliases section
- *(desktop)* Add the tts filters section
- *(desktop)* Add the tts triggers section
- *(desktop)* Add the tts cloud engines section
- *(desktop)* Add the websocket server console screen
- *(desktop)* Add the actions screen list pane
- *(desktop)* Add the actions editor step list
- *(desktop)* Add the actions trigger links and picker
- *(desktop)* Add the actions branch drill-in editing
- *(desktop)* Add the triggers registry list and filters
- *(desktop)* Add the triggers registry config side-sheet
- *(desktop)* Add the triggers registry create picker
- *(desktop)* Add the script editor screen
- *(desktop)* Add the script editor api reference and run modal
- *(components)* Add a secure masked mode to text input
- *(desktop)* Add the global toast host
- *(components)* Add a sparkline chart and wire throughput cards

### 🚜 Refactor
- *(desktop)* Unify add-step and add-trigger into a grid picker
- *(components)* Promote the add picker to a shared grid component
- *(desktop)* Split the actions screen into submodules

## [0.3.0-beta.1] - 2026-07-12
### ⚙️ Miscellaneous Tasks
- *(deps)* Bump crossbeam-channel from 0.5.15 to 0.5.16 (#40)
- *(deps)* Bump tokio-tungstenite, zbus, rubato, and regex
- Release

### 🐛 Bug Fixes
- *(widgets)* Drop private intra-doc link on RowCard::selected
- *(audio)* Adapt the resampler call to the rubato 4.0 process signature

### 📚 Documentation
- *(release)* Release v0.3.0-beta.1

### 🚀 Features
- *(ui)* Scaffold the gpui forge-components and forge-desktop crates
- *(desktop)* Bridge runtime timer ticks into the gpui uptime view
- *(ui)* Port the design tokens into the gpui component kit
- *(ui)* Add the status-dot indicator to the component kit
- *(ui)* Add the tabler icon system to the component kit
- *(ui)* Add the badge family to the component kit
- *(ui)* Add the chip family to the component kit
- *(ui)* Add the button family to the component kit
- *(ui)* Add the card family to the component kit
- *(ui)* Add the interactive row-card to the component kit
- *(ui)* Add the breadcrumb to the component kit
- *(ui)* Add the app footer to the component kit
- *(ui)* Add the side-sheet panel to the component kit
- *(ui)* Add the overlay primitive to the component kit
- *(ui)* Add the base modal card to the component kit
- *(ui)* Add the confirm modal to the component kit
- *(ui)* Add the toggle switch to the component kit
- *(ui)* Add the slider to the component kit
- *(ui)* Add the single-line text input to the component kit
- *(ui)* Add the search input to the component kit
- *(ui)* Add the multi-line text area to the component kit
- *(ui)* Add the type-to-confirm modal to the component kit
- *(ui)* Add the picker modal to the component kit
- *(ui)* Add the data table to the component kit
- *(ui)* Add the overflow menu to the component kit
- *(ui)* Add the chat row to the component kit
- *(ui)* Add the chat input bar to the component kit
- *(ui)* Add the tooltip to the component kit

### 🧪 Testing
- *(components)* Cover icon from_name aliases and asset loading
- *(components)* Cover StatusVariant colors hue mapping and tint
- *(components)* Pin chip active-state fill and ink resolution
- *(components)* Cover button variant color resolution
- *(components)* Cover row-card color resolution across states
- *(components)* Cover version-stage first-dash split
- *(components)* Pin ease_out_cubic curve shape and monotonicity
- *(components)* Pin confirm tone accent to severity palette field
- *(components)* Pin toggle_colors state-to-field mapping and accent gating
- *(components)* Pin slider fraction/value_at clamping and inverse
- *(components)* Cover grapheme-aware text-input editing
- *(components)* Cover multi-line text-area editing
- *(components)* Pin type-to-confirm match, border and bullet mapping
- *(components)* Pin picker item_matches filter semantics
- *(components)* Pin column_flex fixed-vs-flex flexbox mapping
- *(components)* Pin menu actionable_count filtering
- *(components)* Map chat-row badge/platform hues and triggered fan-in
- *(components)* Cover input-bar target-selection bitset logic

## [0.2.0-beta.3] - 2026-07-11
### ⚙️ Miscellaneous Tasks
- Release

### 🐛 Bug Fixes
- *(triggers)* Store created instance config as sparse override diff
- *(home)* Thin row dividers and hairline integration cell gaps
- *(home)* Space glance header and divide every glance row
- *(home)* Render glance row separators at one physical pixel
- *(chat)* Trim breadcrumb to Chat and relabel events filter
- *(chat)* Add users icon to viewers drawer header and drop its close X
- *(chat)* Size the search field to chip height so the bar stops jumping
- *(chat)* Make viewers drawer header a compact inline title with count
- *(ui)* Paint side sheets with the crust surface to match panels
- *(chat)* Use the elevated surface for filter bar and composer field
- *(chat)* Match viewers drawer surfaces to design elevation
- *(chat)* Unify feed and drawer badges as solid role fills
- *(chat)* Scale drawer meta text down to the design font sizes
- *(ui)* Tighten Xs and Sm spacing to the design scale
- *(ui)* Size search input text to the design scale
- *(chat)* Render the viewers drawer as a side panel not an overlay
- *(chat)* Match drawer badge shape, section divider, and button hover
- *(chat)* Show all platform chips and the audience breadcrumb
- *(chat)* Match composer placeholder and platform pill to the design
- *(actions)* Inline section counts, add trigger hint, scale meta text
- *(actions)* Reconcile badge, cards, chips, search, and hovers to design
- *(actions)* Bucket actions by their custom group name
- *(actions)* Fix nav icon, chip glyphs, card hover/click, X hover, button weight

### 📚 Documentation
- *(release)* Release v0.2.0-beta.3

### 🚀 Features
- *(widgets)* Add primary-CTA empty state variant
- *(viewers)* Add live viewer-count aggregate foundation
- *(twitch)* Report live viewer count to the aggregate
- *(youtube)* Poll and report live concurrent viewers
- *(kick)* Poll and report live stream viewers
- *(home)* Show live viewers-now figure on the audience card
- *(chat)* Show live viewers and uptime in the page header
- *(chat)* Add toggleable message search in the filter bar
- *(settings)* Name the default theme Default
- *(chat)* Send to a multi-select of platform targets

### 🚜 Refactor
- *(ui)* Reskin Triggers registry to match design
- *(ui)* Reskin Action Editor rows and rename glyph
- *(ui)* Reskin Event Feed chips, toolbar, and inspector
- *(ui)* Reskin Globals with hover rows and multiline editor
- *(ui)* Reskin TTS Filters stages and Voice Aliases
- *(ui)* Reskin Script Editor toolbar, pills, and API catalog
- *(ui)* Reskin toggle accents, toast stacking, and modals
- *(ui)* Reskin Settings info rows and add server token caveat
- *(ui)* Reskin shell nav grouping, hover guard, and footer
- *(ui)* Reskin Chat badges, cheer icon, and filter bar
- *(nav)* Match sidebar structure to design

### 🧪 Testing
- *(widgets)* Cover theme-id round-trip, vip badge distinctness, scope namespace
- *(chat)* Cover display_text mention-split and extended badge set_ids
- *(chat)* Pin moderation step config-key contract and prune tautologies
- *(triggers)* Pin sparse override diff prunes revert-to-default
- *(runtime)* Pin live-viewer aggregate sum/absent/drop/empty
- *(platforms)* Cover viewer-poll live/absent/transient mapping

## [0.2.0-beta.2] - 2026-07-05
### ⚙️ Miscellaneous Tasks
- Release

### 🐛 Bug Fixes
- *(widgets)* Fire popover menu item click before dismissing menu
- *(ui)* Keep modal open when clicking inside its card

### 🚀 Features
- *(ui)* Add theme picker with persistence
- *(ui)* Add slider primitive and adopt it in TTS
- *(ui)* Add multiline text_area field and adopt it
- *(ui)* Add skeleton loader and fix false-empty registry flicker
- *(ui)* Add inline rename to globals and script rows
- *(ui)* Add Esc and Ctrl+Enter keyboard affordance to overlays

### 🚜 Refactor
- *(ui)* Reskin Actions detail pane to match design
- *(ui)* Reskin Actions list rows with hover overflow menu
- *(ui)* Unify toggle switches on one sized primitive
- *(obs)* Swap OBS panel toggle onto shared switch primitive
- *(ui)* Unify modal chrome with size and icon-tile slots
- *(ui)* Unify page headers on the breadcrumb primitive
- *(ui)* Consolidate status footers on one primitive
- *(widgets)* Add canonical state_icon dispatcher
- *(ui)* Fold badge builders into one and unify platform identity
- *(ui)* Consolidate filter chips on one primitive
- *(ui)* Make card a flexible builder and adopt on Home
- *(ui)* Collapse overview cards and converge metric sizing
- *(ui)* Adopt shared card across TTS surfaces
- *(ui)* Add shared row_card primitive and adopt it
- *(ui)* Reskin Home health strip and event rows
- *(ui)* Reskin Platforms and letter-tile the builtin hero

### 🧪 Testing
- *(tts)* Enable twitch emote source in stage-order fixtures

## [0.2.0-beta.1] - 2026-07-04
### ⚙️ Miscellaneous Tasks
- Release

### 🐛 Bug Fixes
- *(ui)* Align palette hexes with per-theme design values
- *(ui)* Tighten button padding, unify radius and label size
- *(ui)* Align input backgrounds, padding, and focus ring with design
- *(twitch)* Wire quick actions to real shoutout/ad/title runners
- *(ui)* Scroll event feed to bottom when auto-scroll is on
- *(tts)* Wire dashboard now-speaking, queue, and live volume
- *(script)* Enforce persisted op-limit and timeout at execution
- *(tts)* Hot-register cloud engines and reflect membership in badge
- *(server)* Re-apply persisted settings on server restart
- *(runtime)* Test-run fires trigger once and honors its phrase
- *(ui)* Dim disabled trigger instances in action editor
- *(runtime)* Honor configured persisted flag in globals runners
- *(app)* Revert globals persist toggle on write failure
- *(audio)* Persist output device preference and resolve it at boot
- *(hotkey)* Re-register persisted bindings at boot
- *(ui)* Remove dead trigger-row overflow glyph
- *(storage)* Update globals persisted flag without bumping writes
- *(app)* Stop inflating global writes counter on persist toggle
- *(widgets)* Delete zero-consumer client-row and overlay-file-list widgets
- *(tts)* Gate general emote strip on strip_twitch_emotes
- *(ui)* Gate trigger-instance delete behind confirm modal
- *(ui)* Reachable globals delete with confirm and undo
- *(ui)* Gate Actions delete/unlink behind shared confirm modal
- *(ui)* Make script delete reachable and confirm-gated, add rename
- *(ui)* Gate last 4 destructive actions behind confirm modal
- *(storage)* Make global rename atomic and collision-checked
- *(ui)* Validate global names and lock kind on edit
- *(ui)* Validate script body and guard dirty-state on navigation
- *(storage)* Copy trigger-instance links on action duplicate
- *(ui)* Surface export/replay/script/trigger-delete failures as toasts
- *(widgets)* Add toast drop-shadow and undo accent color
- *(twitch)* Feed live health deltas instead of dropping the sender
- *(youtube)* Wire connected-state builtin bundle end to end
- *(ui)* Feed connectivity resolver to sidebar dots and platform cards
- *(ui)* Feed home throughput sparkline real ev/s samples
- *(ui)* Read real emitter fields in event summaries
- *(ui)* Walk caused_by edge for event feed CAUSED section
- *(runtime)* Preserve nested branch/loop/switch step telemetry
- *(ui)* Toast chat/TTS async outcomes and guard Replay double-fire
- *(ui)* Resolve triggered-action chat badge via caused_by correlation
- *(ui)* Carry youtube member level and milestone into chat row
- *(tts)* Source engine and voice pickers from the live registry
- *(chat)* Render mentions inline and cover the full badge roster

### 🚀 Features
- *(ui)* Add Inter Medium/SemiBold font weight axis
- *(tts)* Wire voice-alias resolver to strategy and CRUD
- *(tts)* Persist TTS trigger source toggles
- *(tts)* Gate speak sub-action by message source toggles
- *(tts)* Strip emote tokens from reward-sourced speech
- *(widgets)* Add shared destructive-confirm modal primitive
- *(ui)* Thread undo action through ToastMsg::Fired contract
- *(obs)* Live metrics, cold-connect status, and catalog fixes
- *(widgets)* Add status dot to sidebar FlatLink
- *(twitch)* Poll live viewer count into health metrics
- *(script)* Emit script.log bus events and count forge::error calls
- *(ui)* Stream script console output from the event bus
- *(ui)* Load Home stats on cold boot, surface failures, wire Import
- *(triggers)* Add row overflow menu with rename and use-as-template
- *(triggers)* Make instance config editable with per-field revert
- *(tts)* Add block-from-TTS toggle to voice alias form
- *(chat)* Dispatch timeout, ban, and TTS-block from viewer drawer
- *(ui)* Add Discord, MIDI, Hotkey sidebar entries
- *(settings)* Render version card and recent releases

### 🚜 Refactor
- *(ui)* Unify bespoke dividers onto shared primitive
- *(server)* Remove dead server-control update-arms
- *(settings)* Remove vacuum button absent from design
- *(ui)* Derive connectivity from one shared 5-roster resolver
- *(ui)* Remove dead Logs screen and sidebar-group scaffolding
- *(widgets)* Extract shared platform identity letter-tile

### 🛠️ Build
- *(deps)* Bump notify-rust to 4.18

### 🧪 Testing
- *(ui)* Pin palette structural tokens to per-theme design values
- *(script)* Guard persisted op-limit load and enforcement
- *(tts)* Guard speak volume clamp, payload, and resolver commands
- *(tts)* Guard cloud engine badge registry-membership derivation
- *(runtime)* Guard record store-only with single replay delivery
- *(app)* Cover configured phrase in synthesized test event
- *(storage)* Cover globals persisted query and flag round-trip
- *(runtime)* Preserve persisted flag across globals runners
- *(app)* Revert globals persist toggle on write failure
- *(runtime)* Cover speak source-gating classify and toggle seam
- *(app)* Prune tautological trigger-synthesis tests
- *(hotkeys)* Cover stale hotkey-combo orphan cleanup
- *(ui)* Pin cheer detail renders as inline cheer body
- *(runtime)* Cover nested branch/loop/switch step telemetry tagging
- *(script)* Cover script.log emission and forge::error counting

## [0.1.0] - 2026-07-03
### ⚙️ Miscellaneous Tasks
- Release

### 🐛 Bug Fixes
- *(app)* Show honest placeholders for unknown viewer stats
- *(platform)* Serialize PlatformId::YouTube as "youtube"
- *(app)* Emit canonical chat.send success kind for kick/youtube
- *(chat)* Disable unimplemented viewer-menu actions
- *(server)* Release inner mutex before drain in ServerHandle::stop
- *(server)* Snapshot client rows before async subscription lookups
- *(server)* Bind and shut down server outside the handle write lock
- *(twitch)* Release OAuth flow lock during authorization wait
- *(server)* Snapshot clients before async subscription lookups on metrics tick
- *(server)* Clone ServerHandle out of the lock before accessor awaits
- *(storage)* Prune action history and executions in retention task
- *(ui)* Align radius and font scales with design tokens

### 🚀 Features
- *(platform)* Add connection-state event and shared-self chat trait
- *(twitch)* Realize ChatPlatform with owned event stream
- *(kick)* Realize ChatPlatform with owned event stream
- *(youtube)* Realize ChatPlatform with poller-backed lifecycle
- *(storage)* Add ActionRepo::record_execution production write path
- *(runtime)* Record action executions to telemetry table

### 🚜 Refactor
- *(storage)* Remove orphaned test-only execution insert helper

### 🛠️ Build
- *(deps)* Bump aes-gcm to 0.11 and refresh lockfile

### 🧪 Testing
- *(kick)* Cover ChatPlatform lifecycle, send-reauth and control delegation
- *(youtube)* Cover ChatPlatform connect/disconnect transitions and dedup
- *(types)* Assert exact wire strings for all PlatformId variants
- *(app)* Add chat.send mapping regression tests in event_feed
- *(storage)* Cover record_execution telemetry round-trip
- *(runtime)* Cover ActionEngine telemetry write path
- *(twitch)* Cover one-shot OAuth flow consumption
- *(server)* Cover stop idempotency and client-snapshot introspection
- *(storage)* Cover retention pruning of action_history and executions
- *(storage)* Cover decrypt rejecting wrong-length nonce

## [0.1.0-beta.16] - 2026-06-30
### ⚙️ Miscellaneous Tasks
- *(deps)* Bump actions/cache from 5 to 6 (#36)
- *(deps)* Bump arc-swap from 1.9.1 to 1.9.2 (#38)
- *(deps)* Bump mockall from 0.14.0 to 0.15.0 (#39)
- *(deps)* Bump open from 5.3.5 to 5.3.6 (#37)
- Release

### 🐛 Bug Fixes
- *(runtime)* Cancel in-flight action on queue clear without keep-current
- *(runtime)* Execute flow-control inline sub-chains
- *(app)* Show add-sub-action modal on action editor screen
- *(app)* Populate action/queue/trigger/script select options
- *(app)* Make the action editor reachable from actions
- *(app)* Anchor action context menu to its trigger button
- *(app)* Add script editor to the sidebar navigation
- *(app)* Complete sidebar nav and drop dead builtin screen

### 📚 Documentation
- *(readme)* Document expanded sub-actions and flow control
- *(release)* Release v0.1.0-beta.16

### 🚀 Features
- *(runtime)* Add re-entrant chain executor with control-flow signals
- *(runtime)* Add bounded condition evaluator with literal fast-path
- *(audio)* Add stoppable playback handle for in-flight clips
- *(tts)* Add speak queue control and query dispatch surface
- *(runtime)* Add string manipulation sub-action runners
- *(runtime)* Add math and random sub-action runners
- *(runtime)* Add datetime sub-action runners
- *(runtime)* Add sandboxed file write, delete and list sub-actions
- *(runtime)* Add globals decrement, toggle and array sub-actions
- *(runtime)* Add local arg set sub-action runner
- *(runtime)* Add per-user variable sub-action runners
- *(runtime)* Add queue pause, resume and clear sub-actions
- *(runtime)* Add custom event emit sub-action runner
- *(runtime)* Add server broadcast sub-action runner
- *(runtime)* Add notify, clipboard and url-open sub-actions
- *(runtime)* Add trigger test-fire sub-action runner
- *(runtime)* Add HTTP egress sub-actions with SSRF guard
- *(tts)* Add TTS queue control and alias sub-actions
- *(soundboard)* Add stop, stop-all and master-volume sub-actions
- *(runtime)* Add action and trigger enable/disable sub-actions
- *(runtime)* Add re-entrant action.run with RunContext executor
- *(runtime)* Add flow-control composite and signal sub-actions
- *(runtime)* Add action.cancel to stop in-flight action runs
- *(actions)* Author flow-control nested sub-chains in editor

### 🚜 Refactor
- *(net)* Relocate SSRF address classifier to shared crate
- *(actions)* Drop superseded sub-action service methods
- *(app)* Consolidate action list and editor into one screen

### 🧪 Testing
- *(runtime)* Cover chain executor depth, cancel and signal mapping
- *(runtime)* Cover bounded condition evaluator and fast-path parity
- *(tts)* Cover speak queue control and query dispatch surface
- *(runtime)* Cover string sub-action runner edge cases
- *(runtime)* Cover math/random sub-action runners and MathEvaluator
- *(runtime)* Cover datetime sub-action runners
- *(runtime)* Cover sandboxed file sub-actions, prune moved tests
- *(runtime)* Cover globals decrement, toggle and array sub-actions
- *(runtime)* Cover per-user variable and local-arg set runners
- *(runtime)* Cover queue control runners via scheduler cell
- *(runtime)* Cover script.emit_event custom-event round-trip
- *(runtime)* Cover server.broadcast overlay round-trip contract
- *(runtime)* Cover notify/clipboard/url-open runners + url scheme gate
- *(runtime)* Cover trigger test-fire runner dispatch and outputs
- *(net)* Cover SSRF address classifier at shared crate home
- *(runtime)* Cover HTTP egress client and core.http runners
- *(tts)* Cover TTS control runner dispatch and arg marshaling
- *(soundboard)* Cover stop, stop-all and master-volume sub-actions
- *(runtime)* Cover action/trigger enable/disable/toggle state runners
- *(runtime)* Cover action.run composite and RunContext leaf
- *(runtime)* Cover flow-control sub-action runners
- *(runtime)* Cover action.cancel runner and cancel registry
- *(actions)* Cover nested sub-chain nav and switch cases
- *(app)* Cover action-screen consolidation routing
- *(app)* Guard Instant subtraction against Windows underflow

## [0.1.0-beta.15] - 2026-06-26
### ⚙️ Miscellaneous Tasks
- *(deps)* Bump actions/checkout from 6 to 7 (#33)
- *(deps)* Update to latest compatible and fix time deprecation
- Release

### 🐛 Bug Fixes
- *(ui)* Resolve trigger labels and picker groups from registry
- *(ui)* Localize picker sub-groups and complete platform filter chips
- *(storage)* Rename kind-ids in place so FK-linked defaults survive
- *(ui)* Surface database-open failure on an error screen
- *(tts)* Stop-all clears the speak queue, not just the UI list
- *(scheduler)* Preserve pause across a blocking-flip reconfigure
- *(deps)* Bump quinn-proto and memmap2 to clear security advisories

### 🚀 Features
- *(obs)* Add scene-family triggers and explicit event subscription
- *(obs)* Add streaming lifecycle triggers
- *(obs)* Add recording lifecycle triggers
- *(obs)* Add studio-mode and transition triggers
- *(obs)* Add audio source triggers
- *(obs)* Add input lifecycle and scene-item visibility triggers
- *(obs)* Add scene-item lock-state trigger
- *(obs)* Add source-filter triggers
- *(obs)* Add scene-lifecycle and profile/collection-list triggers
- *(obs)* Add virtual-camera triggers
- *(obs)* Add connection lifecycle triggers
- *(obs)* Add preview-scene, transition, volume and input-settings sub-actions
- *(obs)* Add recording-pause, resume, toggle and stream-caption sub-actions
- *(obs)* Add replay-buffer and studio-mode sub-actions
- *(obs)* Add scene/source/status/settings lookup sub-actions
- *(vtube)* Add model, hotkey, and expression triggers
- *(vtube)* Add face-tracking and item triggers
- *(vtube)* Add move-item sub-action runner
- *(vtube)* Add state-lookup sub-action runners
- *(midi)* Add pitch-bend and program-change triggers
- *(midi)* Add device-connected and device-disconnected triggers
- *(discord)* Add send-file and delete-message webhook runners
- *(storage)* Migrate persisted midi/hotkey/discord kind-ids
- *(ui)* Add New Queue creation modal
- *(ui)* Wire voice-alias assign, edit, delete, and play preview
- *(ui)* Wire TTS dashboard transport and filter speak preview
- *(ui)* Wire overlay-folder Browse to a native picker
- *(ui)* Wire live-chat Shoutout and Whisper to Twitch sub-actions
- *(ui)* Reveal the overlay folder from the server screen
- *(ui)* Add a Configure modal to rename and re-flag a queue
- *(integrations)* Add BuiltinControl lifecycle trait
- *(obs)* Implement BuiltinControl reconnect and disconnect
- *(vtube)* Implement BuiltinControl reconnect and disconnect
- *(twitch)* Implement BuiltinControl for the Twitch integration
- *(kick)* Implement BuiltinControl with genuine token refresh
- *(ui)* Wire integration header actions to BuiltinControl
- *(storage)* Persist TTS filter rules and pipeline settings
- *(tts)* Add hot-reloadable pipeline config and filter mapping
- *(tts)* Wire filters screen to storage and live pipeline
- *(runtime)* Add live queue register, deregister, reconfigure
- *(queues)* Register and reconfigure queues with the live scheduler
- *(kick)* Broadcast chat connection state via watch channel
- *(kick)* Expose lifecycle controls in the integration detail
- *(kick)* Expose the working token refresh as a header action
- *(twitch)* Refresh OAuth tokens proactively and on 401
- *(twitch)* Wire the token refresher into the Helix transport
- *(twitch)* Make the Helix token source proactively refresh

### 🚜 Refactor
- *(midi)* Rename input trigger kind-ids to catalog scheme
- *(discord)* Rename webhook sub-action kind-ids to catalog scheme
- *(hotkey)* Rename pressed-trigger kind-id to catalog scheme

### 🧪 Testing
- *(obs)* Cover scene-family trigger matching and arg stacks
- *(obs)* Cover streaming lifecycle trigger discrimination
- *(obs)* Cover recording lifecycle trigger discrimination
- *(obs)* Cover studio-mode and transition trigger discrimination
- *(obs)* Cover audio source trigger family
- *(obs)* Cover source input lifecycle and scene-item visibility triggers
- *(obs)* Cover scene-item lock-state trigger
- *(obs)* Cover source-filter trigger family
- *(obs)* Cover scene-lifecycle and profile/collection-list trigger discrimination
- *(obs)* Cover virtual-cam and connection-lifecycle triggers
- *(obs)* Consolidate runner mock and cover new sub-actions
- *(obs)* Cover record pause/resume/toggle and stream caption runners
- *(obs)* Cover no-config replay and studio sub-action runners
- *(obs)* Cover lookup sub-action arg-stack extraction
- *(vtube)* Cover model/hotkey/expression trigger match and args
- *(vtube)* Cover tracking and item triggers + dispatch
- *(vtube)* Consolidate runner mock sinks into shared test double
- *(vtube)* Cover item-move noop, dispatch, fade, interpolation
- *(vtube)* Cover lookup sub-action arg-stack extraction
- *(app)* Cover all vtube sub-action runners in boot wiring
- *(midi)* Cover pitch-bend and program-change decode + triggers
- *(midi)* Cover device hotplug trigger matching and arg stack
- *(discord)* Cover send-file and delete-message webhook runners
- *(storage)* Cover discord blob remap and midi/hotkey id migration
- *(ui)* Cover trigger-picker grouping and sub-group labels
- *(storage)* Cover FK-linked default survives kind-id rename
- *(ui)* Cover New Queue modal state transitions and empty-name guard
- *(tts)* Cover voice-alias form, delete-gate, and preview state machine
- *(integrations)* Cover BuiltinControl token-safety and missing-creds guards
- *(storage)* Cover TTS filter repo round-trips and migration
- *(tts)* Cover filter mapping and hot-reload handle
- *(tts)* Cover filters screen update logic
- *(scheduler)* Cover live-membership register, deregister, reconfigure
- *(scheduler)* Regress blocking-flip preserves pause
- *(queues)* Cover live-membership badge transitions and pruning
- *(twitch)* Cover token refresh round-trip, back-compat, rotation

## [0.1.0-beta.14] - 2026-06-18
### ⚙️ Miscellaneous Tasks
- Release

### 🐛 Bug Fixes
- *(ui)* Group kick triggers under a kick picker section
- *(ui)* Color youtube and kick sub-action category pills
- *(kick)* Keep chat receive loop alive after connect
- *(kick)* Expose message_id and repair delete-message default
- *(kick)* Point reward-id hints at the resolvable arg
- *(kick)* Dedupe redemptions against the live pending set

### 📚 Documentation
- *(readme)* Describe kick official write tier and triggers
- *(release)* Release v0.1.0-beta.14

### 🚀 Features
- *(storage)* Migrate kick trigger kind_ids to canonical scheme
- *(kick)* Open write tier — full oauth scopes + moderation/rewards caps
- *(kick)* Add chat send + delete sub-action runners
- *(kick)* Add ban/timeout/unban moderation sub-action runners
- *(kick)* Add channel update-info sub-action runner
- *(kick)* Add channel-reward create/update/delete sub-action runners
- *(kick)* Add redemption accept/reject sub-action runners
- *(kick)* Add chat.command trigger descriptor
- *(kick)* Add livestream status, metadata, redemption triggers
- *(kick)* Add channel and redemption GET poll read methods
- *(kick)* Add livestream and redemption poll loop task
- *(app)* Wire kick sub-actions and poll loop into runtime

### 🚜 Refactor
- *(kick)* Rename trigger ids to catalog-canonical scheme
- *(kick)* Run poll loop detached without shutdown handle

### 🧪 Testing
- *(storage)* Cover kick kind_id rename data migration
- *(kick)* Cover chat send/delete runners + write scopes
- *(kick)* Cover ban/timeout/unban moderation runners and client
- *(kick)* Cover channel update-info runner and transport
- *(kick)* Cover reward CRUD client and runner guards
- *(kick)* Cover redemption accept/reject batching and guards
- *(kick)* Cover chat-command trigger prefix match and arg split
- *(kick)* Cover poll-trigger arg-stack nested field extraction
- *(kick)* Cover channel and redemption GET poll read methods
- *(kick)* Cover poller dedupe, channel diff, and emit gating

## [0.1.0-beta.13] - 2026-06-16
### ⚙️ Miscellaneous Tasks
- *(deps)* Bump tower-http from 0.6.11 to 0.7.0 (#28)
- *(deps)* Bump fluent from 0.16.1 to 0.17.0 (#29)
- *(deps)* Bump regex from 1.12.3 to 1.12.4 (#30)
- *(deps)* Bump cpal from 0.18.0 to 0.18.1 (#32)
- *(deps)* Bump fluent-langneg from 0.13.1 to 0.14.2 (#31)
- Release

### 🐛 Bug Fixes
- *(deps)* Pin fluent-langneg to 0.13 to match fluent stack
- *(ui)* Show youtube triggers in their own picker group

### 📚 Documentation
- *(readme)* Expand youtube trigger and sub-action coverage
- *(release)* Release v0.1.0-beta.13

### 🚀 Features
- *(storage)* Migrate youtube trigger kind_ids to canonical scheme
- *(youtube)* Add chat send-message sub-action runner
- *(youtube)* Add ban, timeout, and unban sub-action runners
- *(youtube)* Add moderator add and remove sub-action runners
- *(youtube)* Add chat delete-message sub-action runner
- *(youtube)* Add stream metadata update sub-action runners
- *(youtube)* Add message-deleted and membership-gift triggers
- *(youtube)* Add stream title-changed trigger

### 🚜 Refactor
- *(youtube)* Rename trigger ids to catalog-canonical scheme
- *(youtube)* Consolidate ban and timeout into user_banned trigger

### 🧪 Testing
- *(storage)* Cover youtube kind_id rename migration
- *(youtube)* Cover chat send-message sub-action runner
- *(youtube)* Cover ban, timeout, and unban moderation runners
- *(youtube)* Cover moderator add and remove runners
- *(youtube)* Cover chat delete-message sub-action runner
- *(youtube)* Cover stream metadata update runners and merge contract
- *(youtube)* Cover message-deleted and membership-gift triggers
- *(youtube)* Cover stream title-changed trigger
- *(ui)* Cover youtube trigger group in picker dispatch

## [0.1.0-beta.12] - 2026-06-15
### ⚠️ BREAKING CHANGES
- **twitch**: stored Twitch tokens lack new scopes; reauth at next connect
- **twitch**: create-marker needs new user:manage:broadcast OAuth scope

### ⚙️ Miscellaneous Tasks
- *(deps)* Bump actions/cache from 4 to 5 (#27)
- Release

### 🎨 Styling
- *(twitch)* Apply rustfmt to reward toggle runners

### 🐛 Bug Fixes
- *(twitch)* Count chat-message length in chars not bytes
- *(i18n)* Render feed-time pattern as literal text not Fluent refs
- *(twitch)* Correct cheer and shared-chat fields in chat events
- *(twitch)* Categorize sub-actions by domain not platform
- *(twitch)* Categorize follow, stream, points, hype, charity triggers
- *(app)* Resolve queue descriptions on the render thread
- *(ci)* Build release notes from prev-tag range not --latest
- *(storage)* Persist credential key in file not OS keyring
- *(ui)* Align credential notice with local encryption
- *(actions)* Drive sub-action picker from the runner registry

### 📚 Documentation
- *(readme)* Expand twitch trigger and sub-action coverage
- *(release)* Release v0.1.0-beta.12

### 🚀 Features
- *(twitch)* Route EventSub notifications by subscription type
- *(registry)* Add moderation and channel-points trigger categories
- *(twitch)* Route Helix calls through shared mockable transport
- *(twitch)* Add Helix sub-action path with chat announcement runner
- *(twitch)* Add cheer-message and shared-chat-message triggers
- *(twitch)* [**breaking**] Request full-tier OAuth scopes for runners and triggers
- *(twitch)* Add delete-message, clear, and set-mode sub-actions
- *(twitch)* Add ban, timeout, unban, and warn sub-actions
- *(twitch)* Add moderator, VIP, and shield-mode sub-actions
- *(twitch)* Add chat reply and whisper sub-actions
- *(twitch)* [**breaking**] Add channel-info and stream-marker sub-actions
- *(twitch)* Add shoutout and raid sub-actions
- *(twitch)* Add run-ad and snooze-ad sub-actions
- *(twitch)* Add create-reward channel-points sub-action
- *(twitch)* Add update-reward channel-points sub-action
- *(twitch)* Add reward enable, disable, pause, resume sub-actions
- *(twitch)* Add delete-reward and redemption-status sub-actions
- *(twitch)* Enforce Helix rate-limit budget with shared token bucket
- *(twitch)* Add poll start and end sub-actions
- *(twitch)* Add prediction start sub-action
- *(twitch)* Add prediction lock, cancel, and resolve sub-actions
- *(twitch)* Add get-current-goal sub-action
- *(twitch)* Add automod approve and deny message sub-actions
- *(twitch)* Add automod update-settings sub-action
- *(twitch)* Add automod blocked-term add and remove sub-actions
- *(twitch)* Add guest-star invite, assign, and remove sub-actions
- *(twitch)* Add guest-star update-slot and end-session sub-actions
- *(twitch)* Wire follow and stream online/offline triggers
- *(twitch)* Wire channel-points redemption trigger
- *(twitch)* Wire chat message-deleted and cleared triggers
- *(twitch)* Wire hype train begin/progress/end triggers
- *(twitch)* Wire charity donation and campaign lifecycle triggers
- *(twitch)* Wire ban, timeout, and unban triggers
- *(twitch)* Wire moderator add/remove and shield mode triggers
- *(twitch)* Wire shoutout, suspicious-user, and warning triggers
- *(twitch)* Wire poll begin/progress/end triggers
- *(twitch)* Wire prediction begin/progress/lock/end triggers
- *(twitch)* Wire goal begin/progress/end triggers
- *(twitch)* Wire reward CRUD and redemption-updated triggers
- *(twitch)* Wire automod message-held and chat-settings triggers
- *(twitch)* Wire guest-star session and settings triggers
- *(twitch)* Wire automod settings/terms/message-updated triggers
- *(twitch)* Wire shared-chat session begin/end/update triggers
- *(twitch)* Wire channel-update, ad-break, auto-reward triggers
- *(twitch)* Wire guest-star guest-updated trigger
- *(twitch)* Wire raid-sent trigger with direction discriminator
- *(twitch)* Wire vip add and remove triggers
- *(twitch)* Wire unban-request create and resolve triggers
- *(twitch)* Wire whisper-received trigger with text filters
- *(twitch)* Wire guest-star slot-updated trigger
- *(twitch)* Wire warning-sent trigger
- *(twitch)* Wire user-update account trigger

### 🚜 Refactor
- *(ui)* Fold twitch reauth into panel message

### 🧪 Testing
- *(twitch)* Cover Helix transport seam, chat send, and dispatch table
- *(twitch)* Add regression for multibyte message length limit
- *(twitch)* Cover announcement runner execution, limits, and registration
- *(twitch)* Cover cheer and shared-chat triggers with payload surfacing
- *(twitch)* Cover moderation runners request shape and mode matrix
- *(twitch)* Cover user-moderation runners resolve-then-act flow
- *(twitch)* Cover moderation-roles runners and shield mode
- *(twitch)* Cover reply-chat and send-whisper runners
- *(i18n)* Add regression for fmt_feed_time_pattern literal resolution
- *(twitch)* Cover channel-info and stream-marker runners
- *(twitch)* Cover shoutout and raid sub-action runners
- *(twitch)* Cover run-ad body shape and snooze-ad runners
- *(twitch)* Cover create-reward runner body mapping and validation
- *(twitch)* Cover update-reward partial-update runner
- *(twitch)* Cover reward enable/disable/pause/resume runners
- *(twitch)* Cover delete-reward and redemption-status runners
- *(ratelimit)* Cover token-bucket grant, throttle, and cooldown
- *(twitch)* Cover helix throttle loop and 429 backoff feed
- *(twitch)* Cover poll start and end runners
- *(twitch)* Cover prediction.start runner and validation
- *(twitch)* Cover prediction lock/cancel/resolve runners
- *(twitch)* Cover get-current-goal outputs and is_achieved derivation
- *(twitch)* Cover automod approve and deny message runners
- *(twitch)* Cover automod update-settings merge and overall modes
- *(twitch)* Cover add/remove blocked-term runners
- *(twitch)* Cover guest-star invite/assign-slot/remove runners
- *(twitch)* Cover guest-star update-slot and end-session runners
- *(twitch)* Cover channel-points redemption trigger filter and publish
- *(twitch)* Cover chat message-deleted and cleared triggers
- *(twitch)* Cover hype train begin/progress/end triggers
- *(twitch)* Cover charity donation filter and campaign lifecycle publish
- *(twitch)* Cover moderator add/remove and shield mode triggers
- *(twitch)* Cover shoutout, suspicious-user, and warning triggers
- *(twitch)* Cover poll begin/progress/end triggers and publishers
- *(twitch)* Cover prediction begin/progress/lock/end triggers
- *(twitch)* Cover goal begin/progress/end triggers
- *(twitch)* Cover reward CRUD and redemption status-filter triggers
- *(twitch)* Cover automod-hold and chat-settings triggers
- *(twitch)* Cover guest-star session and settings triggers
- *(twitch)* Cover automod settings/terms/message-updated triggers
- *(twitch)* Cover shared-chat session trigger arg-stacks and publishers
- *(twitch)* Cover channel-update, ad-break, auto-reward triggers
- *(twitch)* Cover guest-star guest-updated trigger and publish
- *(actions)* Cover generic sub-action form round-trip
- *(twitch)* Cover vip add/remove arg-stack and dispatch routing
- *(twitch)* Cover unban-request arg stacks and dispatch routing
- *(twitch)* Cover whisper-received trigger filter logic
- *(twitch)* Cover guest-star slot-updated arg stack
- *(twitch)* Cover warning-sent arg-stack and chat-rules marshaling
- *(twitch)* Cover user-update arg stack and PII guard

## [0.1.0-beta.11] - 2026-06-11
### ⚠️ BREAKING CHANGES
- **trovo**: EventSource/PlatformId/ChatSource lose Trovo variant

### ⚙️ Miscellaneous Tasks
- *(workspace)* Drop tautological and useless tests
- *(trovo)* [**breaking**] Remove integration after upstream decommissions streaming
- *(workspace)* Sync lockfile with widgets dev-dependency
- Release

### 🐛 Bug Fixes
- *(storage)* Drop invalid action_history filter from trovo migration
- *(vtube)* Supervisor starts lazily; sub-actions via switchable sink
- *(hotkey)* Read evdev via AsyncFd so exit is not blocked
- *(app)* Shut down integrations and sqlite pool on window close
- *(app)* Nest lifecycle messages under one Message variant
- *(app)* Localize missed quick-actions, console and audio labels
- *(vtube)* Recover switchable sink locks from poisoned state
- *(obs)* Register sub-actions via switchable sink for lazy boot
- *(widgets)* Keep tr-miss key referenced in release builds
- *(discord)* Guard health age-out against Instant underflow
- *(vtube)* Guard health age-out against Instant underflow

### 📚 Documentation
- Refresh README audit and document
- Restore OBS action coverage in README feature list
- Fix install artifacts, restore badges, drop onboarding claim
- *(release)* Release v0.1.0-beta.11

### 🚀 Features
- *(storage)* Add Language enum with persistence
- *(widgets)* Add fluent-rs i18n foundation + tr! macro
- *(app)* Add language picker to Settings → Language pane
- *(app)* Localize navigation and home screens via Fluent keys
- *(app)* Localize settings screens via Fluent keys
- *(app)* Localize actions and triggers screens via Fluent keys
- *(app)* Localize TTS, soundboard and queue screens via Fluent keys
- *(app)* Localize platform and integration screens via Fluent keys
- *(app)* Localize chat, feed, globals and script screens
- *(widgets)* Localize widget prose via Fluent keys
- *(widgets)* Add locale-aware date, number and time formatting
- *(storage)* Add Density enum with persistence
- *(app)* Add UI density picker with live spacing scaling
- *(storage)* Add font override settings accessors
- *(app)* Add interface and monospace font pickers
- *(app)* Add rebindable in-app keyboard shortcuts editor

### 🧪 Testing
- *(storage)* Cover Language enum contract
- *(i18n)* Verify locale key parity, fallbacks and uk plurals
- *(widgets)* Cover locale formatting, density tokens and chords
- *(app)* Cover shortcuts state machine and font preference checks
- *(storage)* Cover density, font accessors and pool shutdown
- *(vtube)* Empty switchable sink rejects calls as NotConnected
- *(obs)* Empty switchable sink rejects calls as Disconnected

## [0.1.0-beta.10] - 2026-06-08
### ⚙️ Miscellaneous Tasks
- Release

### 🚀 Features
- *(storage)* Add transit types for bundle import/export
- *(storage)* Add BundleRepo trait with import/export API
- *(storage-sqlite)* Implement BundleRepo import and export logic

### 🛠️ Build
- *(cache)* Scope save-if to main + drop cache-on-failure

### 🧪 Testing
- *(hotkey)* Fix canonical order in cmdorctrl macos test

## [0.1.0-beta.9] - 2026-06-08
### ⚙️ Miscellaneous Tasks
- Release

### 🎨 Styling
- *(runtime)* Apply rustfmt to script_run_* wrappers
- *(script)* Compress tautological doc comments

### 📚 Documentation
- *(release)* Release v0.1.0-beta.9

### 🚀 Features
- *(script)* Add ForgeApi method catalog + SymbolKind
- *(script)* Add ScriptHttpConfig + http_* settings keys
- *(script)* Add IP deny-list + is_private_or_special helper
- *(widgets)* Add TagListInput<Msg> for chip-style allowlist editing
- *(widgets)* Add ScriptEditorOverlay positioning shell
- *(widgets)* Add Esc + click-outside dismiss to ScriptEditorOverlay
- *(widgets)* Add autocomplete_popup widget, filter, and kind badges
- *(widgets)* Add hover_popover widget + signature formatter
- *(widgets)* Add ScriptEditorWidget composing rhai_editor + overlays
- *(app)* Adopt ScriptEditorWidget in script_editor screen
- *(app)* Add Settings → Scripting sub-screen
- *(app)* Add ScriptEditor toolbar (Debug, Format, API docs)
- *(app)* Add ScriptEditor type-check, Rhai version, Ln/Col pills
- *(app)* Add ScriptEditor run-stats line in console
- *(script)* Add ScriptHttpClient with sandbox validation pipeline
- *(script)* Register forge::http::get and post rhai bindings
- *(runtime)* Wire ScriptHttpClient into RunScript runner
- *(widgets)* Add autocomplete trigger predicate (. :: Ctrl+Space)
- *(script)* Add user-function hover from @input/@return docs

### 🧪 Testing
- *(script)* Rename version-anchored catalog test
- *(widgets)* Add autocomplete pipeline performance budget

## [0.1.0-beta.8] - 2026-06-07
### ⚙️ Miscellaneous Tasks
- Release

### 🎨 Styling
- *(tts-sapi)* Collapse com_stream let-binding for nightly fmt
- *(script)* Condense multi-paragraph docs to single-line invariants

### 📚 Documentation
- *(release)* Release v0.1.0-beta.8

### 🚀 Features
- *(types)* Add AnnotationDiagnostic for script editor surface
- *(script)* Add collect_annotation_diagnostics stub
- *(widgets)* Add RhaiTokenKind enum for syntax highlighter
- *(widgets)* Add tokenize_line rhai lexer
- *(widgets)* Impl iced Highlighter for RhaiHighlighter and wire into rhai_editor
- *(app)* Wire annotation_diagnostics + diagnostic status bar
- *(widgets)* LoomApi signature registry + status-bar type hints
- *(script)* Impl collect_annotation_diagnostics for doc comments

### 🚜 Refactor
- *(widgets)* Rename code_editor to rhai_editor + add RhaiHighlighterSettings

### 🛠️ Build
- *(release)* Link to .sha256 sidecar instead of inline hash

### 🧪 Testing
- *(widgets)* Add rhai lexer correctness fixtures
- *(widgets)* Add highlighter 500-line performance test

## [0.1.0-beta.7] - 2026-06-06
### ⚙️ Miscellaneous Tasks
- *(discord)* Remove unused webhook credential loader/writer
- *(workspace)* Update Cargo.lock for midir workspace dep
- *(workspace)* Update Cargo.lock after MIDI wiring
- *(workspace)* Update Cargo.lock after Hotkey wiring
- Release
- *(deps)* Bump windows from 0.58.0 to 0.62.2 (#22)
- *(deps)* Bump twitch_api from 0.7.2 to 0.8.0 (#23)
- *(deps)* Bump rhai from 1.25.0 to 1.25.1 (#24)
- *(deps)* Bump which from 4.4.2 to 8.0.2 (#25)
- *(deps)* Bump mockall from 0.13.1 to 0.14.0 (#26)
- Migrate version to workspace and apply formatter
- Added assets
- *(deps)* Bump midir/global-hotkey/zbus + adapt cpal 0.18 api

### 🐛 Bug Fixes
- *(discord)* Strip webhook URL from reqwest error messages
- *(discord)* Panic on reqwest client TLS init failure
- *(app)* Handle PickerKind::MidiPort in builtin_detail match arms
- *(app)* Handle missing existing hotkey id in conflict modal
- *(twitch)* Redact bearer token in StoredCredential Debug
- *(twitch)* Strip URLs from reqwest error display
- *(twitch)* Sanitize HelixRequestError display for token leaks
- *(hotkey)* Resolve combo via id lookup in global backend
- *(hotkey)* Gate emit_portal_unavailable to linux
- *(app)* Add description field for cargo-deb packaging
- *(hotkey)* Manually impl send+sync for global backend
- *(tts-sapi)* Import BOOL from windows::core for 0.62
- *(tts-sapi)* Pass rust bool to win32 fns for windows 0.62

### 📚 Documentation
- *(release)* Release v0.1.0-beta.7

### 🚀 Features
- *(discord)* Scaffold forge-discord crate skeleton
- *(discord)* Add DiscordError + WebhookCredential with redacted Debug
- *(discord)* Add DiscordEmbed, DiscordConfig, DiscordClient stub, sink + runners
- *(discord)* Add DiscordRateLimiter with global rate-limit tracking
- *(discord)* Implement embed control-character validation
- *(discord)* Implement webhook HTTP post with rate-limit + retry
- *(discord)* Impl BuiltinStatus + Health + Content + QuickActions
- *(app)* Add discord_client field to RuntimeView
- *(app)* Add Discord boot handler and DiscordClientRef in message
- *(app)* Register Discord sub-actions at startup
- *(midi)* Scaffold forge-midi crate skeleton
- *(midi)* Add MidiError, MidiEvent, MidiOutMessage, MidiPortInfo types
- *(midi)* Add MidiBackend trait with MidirBackend impl and PickerKind::MidiPort
- *(midi)* Implement MIDI byte decoding with message_to_bytes
- *(midi)* Implement supervisor with hot-plug detection and event dispatch
- *(midi)* Implement BuiltinStatus/Health/Content/QuickActions and MidiSink
- *(midi)* Add MidiSend sub-action runner
- *(midi)* Add MidiNoteOn/NoteOff/Cc trigger descriptors
- *(app)* Add midi_client field to RuntimeView
- *(app)* Add MIDI boot handler and MidiClientRef in message
- *(app)* Register MIDI sub-actions and triggers at startup
- *(hotkey)* Scaffold crate with error, combo, and config
- *(hotkey)* Add HotkeyBackend trait with NullBackend and test mocks
- *(hotkey)* Implement PortalBackend with NameOwnerChanged recovery
- *(hotkey)* Implement EvdevBackend as Linux fallback
- *(hotkey)* Implement GlobalHotkeyBackend for Windows and macOS
- *(hotkey)* Implement HotkeyClient with supervisor and health state
- *(hotkey)* Add HotkeyPressed trigger and sub-action registration
- *(hotkey)* Implement BuiltinStatus, BuiltinContent, and QuickActions
- *(app)* Add hotkey_client field to RuntimeView
- *(app)* Add Hotkey boot handler and HotkeyClientRef in message
- *(app)* Register Hotkey triggers and spawn HotkeyClient at startup
- *(widgets)* Add KeyCapture widget for hotkey combo input
- *(app)* Add Settings → Hotkeys screen

### 🚜 Refactor
- *(midi)* Downgrade MidiBackend trait visibility

### 🛠️ Build
- *(release)* Replace cargo-dist with hand-rolled gui packaging matrix
- Optimize build workflow and pass secrets
- *(release)* Install rust toolchain from rust-toolchain.toml

### 🧪 Testing
- *(discord)* Add wiremock delivery, rate-limit, and embed HTTP tests
- *(discord)* Assert webhook URL never appears in error display

## [0.1.0-beta.6] - 2026-06-04
### ⚙️ Miscellaneous Tasks
- Release

### 🐛 Bug Fixes
- *(vtube)* Skip move_model call when all positional coords are None

### 🚀 Features
- *(vtube)* Scaffold forge-vtube crate with error type
- *(vtube)* Add credentials helpers and auth state machine
- *(vtube)* Add VTubeClient with WS connect and envelope codec
- *(vtube)* Add backoff reconnect supervisor with health events
- *(vtube)* Wire AuthenticationTokenRequest and AuthenticationRequest
- *(vtube)* Subscribe model+hotkey+tracking events and emit bus events
- *(vtube)* Impl BuiltinHealth with model / tracking / fps / api metrics
- *(vtube)* Impl BuiltinContent with models, hotkeys, expressions
- *(vtube)* Impl QuickActions (hotkey / expression / model / move)
- *(vtube)* Add hotkey_trigger sub-action runner
- *(vtube)* Add expression_set sub-action runner
- *(vtube)* Add param_set sub-action runner
- *(vtube)* Add model_load sub-action runner
- *(vtube)* Add params_reset sub-action runner
- *(vtube)* Add model_move sub-action runner
- *(vtube)* Register all six runners via register_vtube_sub_actions
- *(app)* Add vtube_client field and boot path to RuntimeView
- *(app)* Connect VTube card to live connection state in stream_apps
- *(app)* Register VTube sub-actions at startup

### 🚜 Refactor
- *(vtube)* Extract BuiltinStatus impl into status.rs
- *(vtube)* Extract supervisor loop into supervisor.rs

## [0.1.0-beta.5] - 2026-06-03
### ⚠️ BREAKING CHANGES
- **tts-cloud**: PollyCredentials gains base_url field (serde default = None)

### ⚙️ Miscellaneous Tasks
- *(workspace)* Update Cargo.lock for forge-tts-cloud
- Release

### 🎨 Styling
- Drop tautological docstrings on TTS core and policy
- Drop repeated Polly 403 comment from match arms and tests

### 🐛 Bug Fixes
- *(tts-cloud)* Redact secrets in credential Debug output
- *(app)* Replace zero-size text placeholders with Space widget
- *(tts-nsspeech)* Unblock macOS build
- *(tts-sapi)* Rewrite against windows-rs 0.58 to unblock build
- *(tts-piper)* Make voices_dir_path test platform-agnostic

### 📚 Documentation
- *(release)* Release v0.1.0-beta.5

### 🚀 Features
- *(tts-core)* Add TtsError::QuotaExceeded variant
- *(tts-core)* Add TtsEngine::test_connection default impl
- *(tts-cloud)* Scaffold feature-gated crate with 4 engine stubs
- *(tts-cloud)* Add retry/timeout/rate-limit policy module
- *(audio)* Add decode_bytes for in-memory audio decoding
- *(tts-cloud)* Implement OpenAI synthesize via retry helper
- *(tts-cloud)* Implement ElevenLabs synthesize via retry helper
- *(tts-cloud)* Fetch ElevenLabs voices from /v1/voices endpoint
- *(tts-cloud)* Implement Azure Speech Service TTS engine
- *(tts-cloud)* [**breaking**] Add Polly SigV4 signer and error types
- *(tts-cloud)* Implement Polly synthesize via retry helper
- *(tts-cloud)* Fetch Polly voices and wire engine with retry
- *(app)* Load cloud TTS credentials and register engines at boot
- *(app)* Add Cloud TTS Engines screen with credentials form

### 🚜 Refactor
- *(speak-queue)* Hold TtsRegistry behind Arc<RwLock>
- *(tts-cloud)* Make EngineFactory credentials field private

### 🧪 Testing
- *(tts)* Remove real-service tests from nsspeech and sapi

## [0.1.0-beta.4] - 2026-06-01
### ⚙️ Miscellaneous Tasks
- *(workspace)* Update Cargo.lock for forge-tts-espeak
- Release

### 🎨 Styling
- Drop tautological rustdoc and stale comments

### 🐛 Bug Fixes
- *(tts-piper)* Gate voice_scan tests under cfg(unix)

### 📚 Documentation
- *(release)* Release v0.1.0-beta.4

### 🚀 Features
- *(tts-espeak)* Scaffold crate with subprocess engine factory
- *(tts-espeak)* Parse espeak-ng --voices into TtsVoice catalog
- *(tts-espeak)* Synthesize via subprocess pipe to PcmBuffer
- *(app)* Register eSpeak-NG engine in TTS engine registry
- *(tts-sapi)* Scaffold crate with stub for non-Windows
- *(tts-sapi)* Add LCID-to-BCP47 conversion and voice metadata helpers
- *(tts-sapi)* Map SynthesisRequest to SAPI rate and SSML pitch
- *(tts-sapi)* Add STA worker thread and ISpVoice lifecycle
- *(app)* Register SAPI engine in TTS engine registry
- *(tts-nsspeech)* Scaffold crate with stub for non-macOS
- *(tts-nsspeech)* Map SynthesisRequest to AVSpeech rate + pitch
- *(tts-nsspeech)* Add AVFoundation worker and synthesis path
- *(app)* Register AVFoundation TTS engine in TTS registry
- *(app)* Show registered TTS engines in Tts → Engines screen

## [0.1.0-beta.3] - 2026-06-01
### ⚙️ Miscellaneous Tasks
- *(workspace)* Regenerate Cargo.lock for forge-platform-kick
- Release

### 📚 Documentation
- *(release)* Release v0.1.0-beta.3

### 🚀 Features
- *(platforms)* Add limited_reason field to PlatformCapabilities
- *(kick)* Scaffold crate with AuthFlow::None and capabilities
- *(runtime)* Register Kick triggers + mark platform Available
- *(kick)* Switch AuthFlow to LocalCallback with OAuth PKCE
- *(kick)* Add OAuth chat-send with credential refresh manager
- *(app)* Wire Kick OAuth through LocalCallbackFlow
- *(app)* Wire Kick boot chat read + OAuth send bridge

## [0.1.0-beta.2] - 2026-05-31
### ⚙️ Miscellaneous Tasks
- *(workspace)* Bump toolchain to 1.96.0
- Remove docs/ — README and in-app docs are canonical
- *(workspace)* Regenerate Cargo.lock for forge-platform-trovo
- Release

### 🐛 Bug Fixes
- *(livechat)* Use platform-specific palette colors for chips
- *(platforms)* Drop coming-soon stubs for YouTube and Trovo
- *(oauth)* Wire Trovo + YouTube Connect through LocalCallbackFlow
- *(app)* Show Platforms/Stream apps parent in builtin breadcrumb
- *(app)* Add Automation/Builtin parents to remaining breadcrumbs

### 📚 Documentation
- *(release)* Release v0.1.0-beta.2

### 🚀 Features
- *(oauth)* Add LocalCallbackDriver with PKCE and CSRF state
- *(twitch)* Switch to OAuth Authorization Code + PKCE
- *(youtube)* Switch to OAuth Authorization Code + PKCE
- *(trovo)* Scaffold crate with AuthFlow factory
- *(trovo)* Implement OAuth Authorization Code flow
- *(trovo)* Add credentials manager with token refresh
- *(trovo)* Add chat WebSocket subscriber
- *(trovo)* Add send-chat action
- *(trovo)* Register chat/spell/gift/follow triggers
- *(runtime)* Wire Trovo credentials + chat into runtime

### 🚜 Refactor
- *(app)* Rename DeviceCodeFlow screen to LocalCallbackFlow
- *(app)* Merge LocalCallbackFlow screen into BuiltinDetail

## [0.1.0-beta.1] - 2026-05-31
### ⚙️ Miscellaneous Tasks
- *(workspace)* Regenerate Cargo.lock for forge-platform-youtube
- Release

### 🐛 Bug Fixes
- *(platform-core)* Gate APP_DIR_NAME on non-macos targets
- Track new modules from earlier SRP refactor commits

### 📚 Documentation
- Add YouTube platform guide + README beta-1 mention
- *(release)* Release v0.1.0-beta.1

### 🚀 Features
- *(events)* Add EventSource::to_platform_id helper
- *(widgets)* Add platform color tokens to ForgePalette
- *(types)* Add PlatformScope and trigger_instances migration
- *(platform-youtube)* Scaffold crate with DeviceCode AuthFlow
- *(registry)* Add KindPlatformContract to descriptor trait
- *(runtime)* Add platform scope guard to TriggerEvaluator
- *(types)* Add UnifiedChatRow and supporting types
- *(runtime)* Add ChatPayload envelope and chat_stream bus bridge
- *(platform-youtube)* Implement GoogleAuthFlow device-code polling
- *(platform-twitch)* Emit _chat payload on chat and events
- *(app)* Add platform-scope picker to trigger editor
- *(platform-youtube)* Add credentials manager with on-demand refresh
- *(platform-youtube)* Add live chat polling with quota guard
- *(platform-youtube)* Register 10 YouTube trigger descriptors
- *(app)* Add DeviceCodeFlow screen for OAuth completion
- *(app)* Refactor LiveChat to render UnifiedChatRow
- *(runtime)* Wire YouTube credentials + chat poller + triggers
- *(app)* Wire Settings platforms to DeviceCodeFlow screen
- *(platform-youtube)* Implement send-chat with liveChatId tracking

### 🚜 Refactor
- *(types)* Promote PlatformId to forge-types
- *(platform-youtube)* Split chat_poller per SRP
- *(app)* Extract LiveChat view into separate module

### 🛠️ Build
- Pass YouTube OAuth credentials to CI builds

## [0.1.0-alpha.16] - 2026-05-29
### ⚠️ BREAKING CHANGES
- **general**: DataProvider::command_repo() removed;
Command/CommandId/CommandPermission/CommandRepo/CommandParser deleted;
migration 0013 drops the commands table

### ⚙️ Miscellaneous Tasks
- *(workspace)* Remove tautological comments
- Release

### 🐛 Bug Fixes
- *(ci)* Install libasound2-dev on Linux for cpal/alsa-sys builds
- *(storage)* Enable foreign_keys pragma on SqliteConnectOptions
- *(app)* Render trigger picker overlay on Actions list page
- *(app)* Make trigger picker assign refresh detail and surface custom vs default
- *(ui)* Click on trigger now moves you to editor

### 📚 Documentation
- *(release)* Release v0.1.0-alpha.16

### 🚀 Features
- *(storage)* Add migration 0012 for trigger_instances and action_trigger_instances tables
- *(types)* Add TriggerInstance and TriggerInstanceId types
- *(storage)* Add TriggerInstanceRepo trait and ReferenceBlock error variant
- *(storage)* Implement SqliteTriggerInstanceRepo and wire DataProvider accessor
- *(registry)* Add effective_config merge helper for Template/Patch model
- *(app)* Wire TriggerRegistry into boot with default-instance upsert
- *(runtime)* Switch TriggerEvaluator to TriggerInstance with effective_config merge
- *(runtime)* Apply effective_config to sub-action steps before execute
- *(app)* Scaffold Triggers Registry screen with empty state
- *(storage)* Add list_all method to TriggerInstanceRepo
- *(app)* Implement Triggers Registry list, filters, side-sheet, and confirm-disable dialog
- *(app)* Remove legacy Commands UI surface
- *(storage)* Add link_action and unlink_action to TriggerInstanceRepo
- *(app)* Migrate ActionDetail from Trigger to TriggerInstance and rewire add-trigger flow
- *(app)* Replace add-trigger modal with 3-Level Picker for Actions side-sheet
- [**breaking**] Remove legacy Commands subsystem across all layers
- *(storage)* Remove legacy Trigger struct and TriggerRepo across all layers
- *(app)* Wire cross-navigation between Actions and Triggers Registry
- *(app)* Add Create Trigger Instance form on Triggers Registry page

### 🧪 Testing
- *(runtime)* Add e2e smoke for Template/Patch trigger and sub-action effective_config

## [0.1.0-alpha.15] - 2026-05-27
### ⚙️ Miscellaneous Tasks
- *(deps)* Bump actions/download-artifact from 7 to 8 (#16)
- *(deps)* Bump actions/upload-artifact from 6 to 7 (#17)
- *(deps)* Bump serde_json from 1.0.149 to 1.0.150 (#18)
- *(deps)* Bump tower-http from 0.6.10 to 0.6.11 (#19)
- *(deps)* Bump sqlx from 0.8.6 to 0.9.0 (#20)
- *(deps)* Bump rhai from 1.24.0 to 1.25.0 (#21)
- Release

### 🐛 Bug Fixes
- *(widgets)* Batch SideSheet layout invalidation
- *(widgets)* Render menu_button panel as overlay, not inline column
- *(app)* Remove redundant menu dismiss wrapper around drawer panel
- *(storage-sqlite)* Adapt query_as calls to sqlx 0.9 SqlSafeStr
- *(twitch)* Migrate builtin quick action templates to SubActionStep
- *(widgets)* Migrate quick action test fixtures to SubActionStep
- *(server)* Migrate test fixtures and spawn_action_engine to registry-based dispatch
- *(storage)* Migrate trigger and action tests to kind_id and SubActionStep

### 📚 Documentation
- *(release)* Release v0.1.0-alpha.15

### 🚀 Features
- *(widgets)* Add SideSheet widget skeleton with overlay layout
- *(storage)* Add sheet_width typed accessors to SettingsRepo
- *(widgets)* Animate SideSheet open/close with eased x-offset
- *(widgets)* Add drag-to-resize handle to SideSheet
- *(registry)* Scaffold forge-registry crate with descriptor and runner traits
- *(twitch)* Implement TriggerKindDescriptor for 7 trigger kinds
- *(audio)* Implement SubActionRunner for soundboard.sound.play and tts.speak.text
- *(obs)* Implement TriggerKindDescriptor and 8 SubActionRunner kinds
- *(runtime)* Migrate sub-actions and triggers to registry-based dispatch
- *(storage)* Migrate trigger and sub-action rows from enum JSON to kind_id format

### 🚜 Refactor
- *(app)* Extract home view fns from app.rs to home.rs
- *(app)* Extract settings view fns to settings.rs
- *(app)* Extract platforms overview view to platforms_view.rs
- *(app)* Extract actions view fns to actions_view.rs
- *(app)* Extract action modal views to actions_modals.rs
- *(app)* Extract navigation helpers to navigation.rs
- *(app)* Extract subscription wiring to subscriptions.rs
- *(app)* Extract tts section view fns to tts_view.rs
- *(app)* Extract boot async helpers to boot.rs
- *(app)* Extract view screen-dispatch router to view_router.rs
- *(app)* Extract page-chrome helpers to page_chrome module
- *(app)* Move boot/server result handlers to boot.rs
- *(app)* Extract Settings message handler to settings.rs
- *(app)* Extract navigate arm to navigation::handle_navigate
- *(app)* Extract viewer-drawer panel to live_chat_drawer.rs
- *(app)* Migrate viewer drawer to SideSheet widget
- *(widgets)* Drop legacy side_sheet fn and sheet_chrome chrome
- *(app)* Split actions.rs into trigger_kinds/forms/telemetry
- *(app)* Split action_editor.rs into view and update layers
- *(widgets)* Split builtin into header/health/quick_actions
- *(app)* Extract globals_variant_editor module from globals_view
- *(actions)* Extract ActionsService; UI dispatches via Tasks
- *(tests)* Introduce mockall
- *(storage)* DataProvider accessors return Arc<dyn XRepo>
- *(app)* Narrow DataProvider args to specific repos
- *(twitch)* Move credential format from forge-app
- *(runtime)* Extract dashboard::compute_stats from forge-app
- *(twitch)* Move EventSub parsers from forge-app
- *(script)* Move script execution from forge-app to forge-script
- *(app)* Nest boot/subsystem variants under Message envelopes
- *(widgets)* Split server.rs into per-widget files
- *(server)* Split protocol/mod.rs into 5 function families
- *(storage)* Split SettingsRepo into KV + typed configs
- *(runtime)* Narrow command-parser and trigger-evaluator services to per-repo Arcs
- *(server)* Narrow DispatchContext to 4 repo Arcs
- *(runtime)* Narrow 7 sub-action handlers from DataProvider to GlobalsRepo
- *(script)* Narrow ForgeApi and run_inline to Arc<dyn GlobalsRepo>
- *(runtime)* Narrow ActionEngine to ActionRepo+HistoryRepo+GlobalsRepo
- *(runtime)* Narrow ActionsService to per-repo Arcs
- *(server)* Narrow AppState and ServerConfig to 4 repo Arcs
- *(app)* Narrow boot to Arc<dyn DataProvider>, drop SqliteBackend _arc helpers
- *(types)* Swap TriggerKind/SubActionSpec enums for kind_id + SubActionStep
- *(ui)* Migrate forge-app to kind_id strings and SubActionStep
- *(obs)* Extract store_and_connect orchestration to forge-obs::credentials
- *(app)* Extract twitch reauth handler from central update

## [0.1.0-alpha.14] - 2026-05-24
### ⚙️ Miscellaneous Tasks
- Release

### ⚡ Performance
- *(chat)* Cache rendered rows with iced::widget::lazy

### 🎨 Styling
- *(widgets)* Bump inline pill padding from Xxs to Xs

### 🐛 Bug Fixes
- *(widgets)* Request redraw on chat username hover state change

### 📚 Documentation
- *(release)* Release v0.1.0-alpha.14

### 🚀 Features
- *(widgets)* Add ChatRowWidget skeleton implementing iced Widget trait
- *(widgets)* Implement ChatRowWidget layout, draw, and update
- *(widgets)* Add dotted underline on chat username hover

### 🚜 Refactor
- *(app)* Introduce RuntimeView and move services to App::rt
- *(app)* Wrap EventArrived payload in Arc
- *(globals)* Migrate globals_view to RuntimeView contract
- *(queues)* Migrate queues_view to RuntimeView contract
- *(feed)* Migrate event_feed to RuntimeView contract
- *(commands)* Migrate commands_view to RuntimeView contract
- *(soundboard)* Migrate soundboard to RuntimeView contract
- *(server)* Migrate server_screen to RuntimeView contract
- *(settings)* Migrate settings_audio to RuntimeView contract
- *(settings)* Migrate settings_websocket to RuntimeView contract
- *(home)* Migrate home to RuntimeView contract
- *(tts-view)* Migrate tts_dashboard to RuntimeView contract
- *(tts-view)* Migrate tts_engines to RuntimeView contract
- *(tts-view)* Migrate tts_filters to RuntimeView contract
- *(tts-view)* Migrate tts_triggers to RuntimeView contract
- *(tts-view)* Migrate voice_aliases to RuntimeView contract
- *(editor)* Migrate script_editor to RuntimeView contract
- *(viewers)* Migrate viewers to RuntimeView contract
- *(workspace)* Rename Integration domain to Builtin
- *(builtin)* Migrate builtin_detail to RuntimeView contract
- *(chat)* Migrate live_chat to RuntimeView contract
- *(actions)* Migrate actions list handler to RuntimeView contract
- *(actions)* Migrate add_action handler into action_editor
- *(actions)* Migrate add_trigger handler to action_editor
- *(actions)* Migrate three sub-action handlers to action_editor
- *(obs)* Move obs_panel handler into module
- *(twitch)* Move twitch_panel handler into module
- *(tts-view)* Inline TTS sub-router into central match
- *(app)* Fan out EventArrived through per-screen on_event
- *(actions)* Nest 5 editor message variants under Actions::Editor
- *(app)* Group per-screen states under app ui struct
- *(app)* Depend on DataProvider trait instead of SqliteBackend
- *(chat)* Publish chat.send.request to bus instead of inline send
- *(widgets)* Convert chat_row API to owned data
- *(widgets)* Apply Spacing tokens to internal paddings
- *(app)* Apply Spacing tokens across screen paddings
- *(widgets)* Switch to ChatRowWidget, delete old chat_row API

## [0.1.0-alpha.13] - 2026-05-22
### ⚙️ Miscellaneous Tasks
- *(widgets)* Drop _v2 naming and remove dead sidebar code
- *(app)* Drop standalone Viewers screen now folded into chat drawer
- *(widgets)* Drop onboarding module and move banner to sections
- *(app)* Drop Settings::Platforms subsection (duplicates top-level)
- Release

### 🎨 Styling
- *(chat)* Highlight usernames on mouse hover
- *(widgets)* Input bar icons and styling
- *(widgets)* Use 4-step font sizes
- *(app)* Rebuild Stream apps overview
- *(app)* Rewrite TTS preview as per-stage cards
- *(actions)* Update actions styling
- *(ui)* Align border/radius tokens and integrate live home screen telemetry

### 🐛 Bug Fixes
- *(widgets)* Vertically center title bar content
- *(widgets)* Vertically center app footer content
- *(widgets)* Anchor sidebar Settings to bottom of viewport
- *(chat)* Use 2-row layout with row separator between messages
- *(livechat)* Align viewer drawer with design and wire username clicks
- *(chat)* Widen viewers drawer to 360px
- *(chat)* Bind drawer detail to clicked viewer with chat fallback
- *(chat)* Pad drawer action buttons so icons clear border
- *(widgets)* Replace unicode glyphs with tabler icons
- *(app)* Replace unicode glyphs with tabler icons
- *(app)* Flatten Platforms and Stream apps in sidebar per design
- *(app)* Align telemetry grid box size with empty placeholders
- *(app)* Show only action count right-aligned in tree group header
- *(app)* Match trigger and sub-action row size with placeholder
- *(app)* Add inline add buttons to triggers and sub-actions headers
- *(app)* Use icon-prefixed ghost buttons for Test run and Duplicate
- *(chat)* Replace meta/filter bars with single page header
- *(home)* Replace global crumb_bar with screen page header

### 📚 Documentation
- *(widgets)* Strip tautological rustdoc from token definitions

### 🚀 Features
- *(widgets)* Add ModalSize design-token enum with 3 widths
- *(widgets)* Add semantic-color alpha helpers to palette
- *(widgets)* Add toast queue, viewport widget, and app wiring
- *(widgets)* Add popover MenuButton and RowActions widgets
- *(chat)* Rebuild layout and add 5 typed chat row renderers
- *(livechat)* Add viewers drawer panel with detail card and list
- *(widgets)* Add username click callback to chat row builders
- *(widgets)* Add hover affordance to chat username and ghost button
- *(widgets)* Switch search_input to Tabler icon and tighten padding
- *(widgets)* Add big_jump_card builder for Home dashboard
- *(app)* Rewrite Home screen and align font sizes to token scale
- *(storage)* Add action telemetry query and execution log
- *(app)* Add action telemetry grid, type filter chips, tree row hover
- *(app)* Add sub-action reorder controls and colored variable display
- *(widgets)* Add external-link icon to complex value preview
- *(app)* Add Platforms overview screen with 2x2 platform cards
- *(app)* Add generic platform/app placeholder for beta-N integrations
- *(app)* Add Commands screen and Settings Language/Shortcuts panes
- *(app)* Inline rename and verious styling
- *(widgets)* Add side_sheet overlay widget
- *(app)* Unify page headers across screens and migrate to side sheets
- *(chat)* Adds emoji and real viewer data

### 🚜 Refactor
- *(widgets)* Compress Spacing enum to 4 design-token variants
- *(widgets)* Compress font constants to 4 design tokens
- *(widgets)* Compress Radius enum to 3 design-token variants
- *(widgets)* Redesign title bar with logo, profile name, version
- *(app)* Reorganize sidebar with section labels per new design
- *(widgets)* Remove version label from title bar
- *(widgets)* Drop version and profile labels from title bar
- *(app)* Uppercase sidebar section labels at source
- *(widgets)* Migrate icons from Bootstrap font to Tabler SVG

## [0.1.0-alpha.12] - 2026-05-21
### ⚙️ Miscellaneous Tasks
- Release

### ⚡ Performance
- *(audio)* Cache cpal device enumeration with 5s TTL and explicit refresh

### 📚 Documentation
- *(readme)* Refresh current status for alpha-12 release
- *(release)* Release v0.1.0-alpha.12

### 🚀 Features
- *(scripts)* Add Variant::Datetime sub-actions ReadFile, RandomInt and forge::time rhai
- *(app)* Add ReadFile and RandomInt to Add SubAction picker
- *(app)* Add Viewers screen with ViewerRepo and platform tracking
- *(app)* Add Viewers screen Settings sub-screens and viewer tracker
- *(app)* Wire Hub hero uptime and title bar 8-subsystem counter
- *(app)* Wire Event Feed export and Actions duplicate button
- *(app)* Retro polish across actions twitch and event feed

### 🚜 Refactor
- *(app)* Rename Hub to Home across messages widgets and state

## [0.1.0-alpha.11] - 2026-05-21
### Deps
- *(libs)* Bump libraries versions

### ⚙️ Miscellaneous Tasks
- *(workspace)* Sync Cargo.lock for tts crate deps
- Release

### 🐛 Bug Fixes
- *(audio)* Adapt to rubato 3.0 and symphonia 0.6 APIs after bump
- *(app)* Register Piper engine and wire CpalSink in speak queue boot
- *(app)* Register Piper engine and wire CpalSink in speak queue boot
- *(ci)* Add libasound2-dev apt dep for cpal Linux build

### 📚 Documentation
- *(release)* Release v0.1.0-alpha.11

### 🚀 Features
- *(tts-core)* Create forge-tts-core crate with TtsEngine trait
- *(voice)* Create forge-voice crate with VoiceAlias and resolver
- *(tts-pipeline)* Create forge-tts-pipeline crate skeleton
- *(tts-piper)* Create forge-tts-piper crate skeleton
- *(speak-queue)* Create forge-speak-queue crate skeleton
- *(storage)* Add VoiceAliasRepo trait and StoredVoiceAlias
- *(storage-sqlite)* Add migration 0007 voice_aliases and repo impl
- *(voice)* Implement VoiceAliasResolver with three strategies
- *(tts-pipeline)* Implement 5-stage process and preview API
- *(tts-piper)* Implement subprocess synthesis and voice scanner
- *(speak-queue)* Implement tokio actor with verbs and bus events
- *(storage)* Add TTS settings keys and pipeline config helpers
- *(types,runtime)* Add SubActionSpec::Speak and SpeakDispatcher
- *(speak-queue)* Expose subscribe() on SpeakQueueHandle
- *(app)* Add TtsSection enum and parameterize Screen::Tts
- *(tts-ui)* Add TTS message types and module declarations
- *(tts-ui)* Add TTS dashboard, engines, filters, triggers, voice aliases screens
- *(tts-ui)* Wire TTS state into App and add tts_section_view routing
- *(tts-ui)* Wire speak queue, SpeakBridge, and SpeakEvent subscription
- *(tts-ui)* Add Speak sub-action to action editor
- *(script)* Wire forge::tts rhai module via SpeakRequester trait

### 🧪 Testing
- *(voice)* Add resolver_deterministic regression tests
- *(voice)* Add resolver_blocked regression tests
- *(voice)* Add resolver_ignore_profile regression tests
- *(tts-pipeline)* Add pipeline_full_flow regression tests
- *(tts-pipeline)* Add pipeline_preview regression tests
- *(speak-queue)* Add queue_per_user_limit regression tests
- *(speak-queue)* Add queue_pause_resume regression tests
- *(speak-queue)* Add queue_priority regression tests
- *(tts-piper)* Add voice_scan regression tests
- *(runtime)* Add speak_dispatch regression tests

## [0.1.0-alpha.10] - 2026-05-21
### ⚙️ Miscellaneous Tasks
- *(workspace)* Update Cargo.lock for new audio deps
- *(workspace)* Update Cargo.lock for forge-soundboard runtime dep
- *(workspace)* Sync Cargo.lock for forge-audio in forge-app deps
- Release

### 🎨 Styling
- *(tests)* Apply rustfmt to alpha-10 regression tests

### 🐛 Bug Fixes
- *(soundboard)* Emit PlaybackFailed on decode and sink-factory errors
- *(app)* Wire BusAudioEventSink so audio events reach the event bus

### 📚 Documentation
- *(readme)* Refresh current status for alpha-10 audio milestone

### 🚀 Features
- *(events)* Add Audio variant to EventSource enum
- *(types)* Add PlaySound SubAction variant with ClipId and OutputDevice
- *(audio)* Create forge-audio crate with AudioSink trait and cpal device discovery
- *(soundboard)* Create forge-soundboard crate with clip schema
- *(storage)* Add SoundboardClipsRepo trait and StoredClip
- *(storage-sqlite)* Add migration 0006 soundboard_clips and repo impl
- *(audio)* Add crossbeam-channel and futures to workspace deps
- *(audio)* Add AudioEvent enum and AudioEventSink trait
- *(audio)* Add convert module with rubato resampler and channel remix
- *(audio)* Add fan_out helper for multi-sink concurrent playback
- *(audio)* Add symphonia decoder for clip files
- *(audio)* Add CpalSink with bounded ring buffer playback
- *(soundboard)* Add AudioSinkFactory trait and CpalSinkFactory
- *(runtime)* Add SoundPlayer trait for soundboard integration
- *(soundboard)* Add BusAudioEventSink and SoundboardPlayer with tests
- *(runtime)* Wire SoundPlayer into PlaySound runner and spawn_action_engine
- *(widgets)* Add volume_slider widget
- *(widgets)* Add output_device_picker widget
- *(widgets)* Add clip_card widget
- *(app)* Add Soundboard screen with grid layout and add-clip modal
- *(app)* Add in-app hotkey subscription for Soundboard
- *(app)* Add Settings Audio sub-screen with device test-tone
- *(app)* Instantiate SoundboardPlayer at boot and wire to App
- *(app)* Wire Soundboard sidebar navigation and screen routing
- *(app)* Add PlaySound option to Add SubAction picker

### 🧪 Testing
- *(audio)* Add convert_correctness and decode_smoke integration tests
- *(soundboard)* Add player_emits_events and player_emits_failed regression tests
- *(runtime)* Add play_sound_dispatch integration tests via action engine

## [0.1.0-alpha.9] - 2026-05-20
### ⚠️ BREAKING CHANGES
- **runtime**: EventLogRepo gains recent_since() method
- **server**: ServerConfig::new now requires data_provider argument
- **server**: TriggerKind gains CodeEvent variant; exhaustive matches must handle it

### ⚙️ Miscellaneous Tasks
- Release

### 🐛 Bug Fixes
- *(app)* Hold tokio runtime guard so background spawns don't panic
- *(app)* Handle tokio runtime init error without panicking
- *(app)* Make sidebar Actions Twitch and OBS items reach real screens
- *(app)* Wire device code copy button and verification URL open
- *(widgets)* Pad onboarding step pills so text doesn't crowd the edges
- *(platform-core)* Surface Twitch device-code response body in errors
- *(storage-sqlite)* Ignore missing migrations to survive binary downgrade
- *(app)* Tighten Home empty card height and add stat row padding
- *(app)* Even Home bottom cards width and zero-default At a glance counts
- *(app)* Always route sidebar Twitch and OBS to IntegrationDetail
- *(platform-core)* Accept Twitch token error format with message field
- *(platform-core)* Accept Twitch scope field as either string or array
- *(storage-sqlite)* Hex-encode digest by byte for sha2 0.11 compat
- *(workspace)* Enable rustls TLS feature on tokio-tungstenite for EventSub
- *(widgets)* Map kebab-case icon names to bundled bootstrap codepoints
- *(platform-twitch)* Align scopes and quick actions with Twitch design
- *(platform-twitch)* Stop chat reconnect loop when token scope is missing

### 📚 Documentation
- *(readme)* Refresh current status for alpha-9 server milestone
- *(release)* Release v0.1.0-alpha.9

### 🚀 Features
- *(server)* Add axum router skeleton with ws/api/overlays routes
- *(storage)* Add 4 server config settings keys
- *(runtime)* [**breaking**] Add EventBus::recent_since with DB fallback
- *(server)* Add bearer-token auth middleware for /api/v1
- *(server)* Add bus-adapter with per-client filter dispatch
- *(server)* Add WsClient state with per-client ev/s tracking
- *(widgets)* Add throughput_sparkline canvas widget
- *(widgets)* Add bearer_token_display widget with mask and reveal
- *(server)* [**breaking**] Add WS protocol envelope and method dispatcher base
- *(server)* Implement subscribe and unsubscribe WS methods
- *(widgets)* Add client_table_row with 3-state dot and chips
- *(widgets)* Add bind_address_card radio widget
- *(server)* Implement getInfo with clients and bandwidth telemetry
- *(server)* Implement getActions and doAction WS methods
- *(widgets)* Add type_to_confirm_modal blocking widget
- *(widgets)* Add overlay_file_list with sizes and browser URL
- *(server)* Implement getCommands, getGlobals, getGlobal, setGlobal
- *(server)* [**breaking**] Implement getUserGlobals and triggerCodeEvent methods
- *(app)* Add Server screen with stats clients and overlay list
- *(server)* Implement getEvents and replayEvent WS methods
- *(app)* Add Settings WebSocket sub-screen with LAN-bind modal
- *(server)* Implement WS authenticate first-frame method
- *(server)* Implement getActiveViewers WS method
- *(server)* Implement getOverlayFiles WS method with sandbox
- *(server)* Add HTTP REST mirror at /api/v1
- *(server)* Serve overlay files with sandbox and CORS toggle
- *(server)* Notify clients of dropped events on backpressure lag
- *(server)* Add ServerHandle stop and restart lifecycle
- *(server)* Guard against unsafe LAN bind without token or flag
- *(server)* Expose auth_state and bind_addr getters on ServerHandle
- *(app)* Add server_subsystem wrapping ServerHandle lifecycle
- *(app)* Autostart server from settings on app boot
- *(app)* Wire server screen restart stop and regenerate buttons
- *(app)* Auto-restart server when WebSocket settings change
- *(app)* Subscribe to live server metrics when Server screen visible
- *(app)* Write tracing logs to daily-rotated files alongside console
- *(widgets)* Bundle Inter and JetBrains Mono so UI looks the same everywhere
- *(app)* Redesign Home empty state with dimmed values and create CTAs
- *(app)* Add Twitch disconnected inline panel with device code mockup
- *(app)* Wire Twitch device code flow polling and credential storage
- *(app)* Reconnect Twitch chat from stored credentials on app boot
- *(app)* Show Twitch connected panel with login when chat session is live
- *(app)* Add OBS disconnected inline panel with form and test connect
- *(platform-twitch)* Impl 4 integration traits for full connected view
- *(app)* Redesign Actions list as grouped table with filters and stats
- *(app)* Add Queues management screen with cards and pause controls
- *(app)* Show re-auth banner when Twitch token scope is missing
- *(platform-twitch)* Subscribe to all EventSub topics with shared tracker
- *(storage)* Aggregate last_ran and runs_24h via HistoryRepo stats_summary
- *(app)* Add Action editor screen with 2-pane tree and sub-action flow
- *(app)* Seed Hub triggers_fired from 24h history and increment on action.done
- *(runtime)* Expose paused_queues query and feed Queues view live state
- *(app)* Treat Drain as pause plus queue.drain_requested bus event
- *(server)* Track http_requests and events_out counters in ServerInfo
- *(app)* Surface live WS client subscriptions in Server screen rows
- *(app)* Scan overlay root from disk and feed Server screen file list
- *(app)* Replace active bool with 3-state liveness on Server client rows
- *(app)* Load Settings WebSocket state from storage and apply overlay config to server
- *(app)* Add hover affordance to Server connected-clients rows
- *(app)* Add kick-to-disconnect hint to Server clients header

### 🚜 Refactor
- *(app)* Remove Onboarding screen and route boot directly to Home
- *(platform-twitch)* Replace custom DCF with twitch_api and twitch_oauth2
- *(widgets)* Rewrite IntegrationDetail layout to match HTML designs
- *(platform-core)* Remove dead custom OAuth code now handled by twitch_oauth2

## [0.1.0-alpha.8] - 2026-05-19
### ⚠️ BREAKING CHANGES
- **storage**: DataProvider gains event_log_repo() method
- **runtime**: EventBus::replay renamed to lookup; replay name reserved for replay_and_publish
- **runtime**: EventBus::new now requires Arc<dyn EventLogRepo>
- **runtime**: none

### ⚙️ Miscellaneous Tasks
- *(workspace)* Update Cargo.lock
- *(deps)* Update lockfile for forge-widgets forge-events dep
- *(workspace)* Update Cargo.lock and rustfmt cleanup
- Release

### 🐛 Bug Fixes
- *(obs)* Align event payloads with RFC-031 and populate caused_by
- *(twitch)* Align observability events with RFC-031 audit
- *(runtime)* [**breaking**] Populate caused_by across full event causation chain
- *(twitch)* Use char-boundary truncation for body_snippet
- *(widgets)* Cap json_viewer recursion depth to prevent stack overflow

### 📚 Documentation
- *(readme)* Remove Twitch client_id manual-setup limitation
- *(readme)* Refresh current status for alpha-8 EventFeed milestone
- *(release)* Release v0.1.0-alpha.8

### 🚀 Features
- *(events)* Add Event::replay flag for replay_and_publish
- *(storage)* [**breaking**] Add EventLogRepo trait and DataProvider extension
- *(storage-sqlite)* Add migration 0005 and EventLogRepo impl
- *(storage)* Add event_log_retention_days settings key
- *(storage-sqlite)* Add background event_log retention pruning task
- *(widgets)* Add source_badge widget with EventSource colors
- *(runtime)* [**breaking**] Add EventBus::replay_and_publish with DB fallback
- *(runtime)* Add ring buffer flush task for event_log persistence
- *(widgets)* Add event_row_observability widget
- *(widgets)* Add causation_chip widget
- *(widgets)* Add json_viewer widget with syntax colors
- *(runtime)* Emit global.set/incr/del observability events per RFC-031
- *(widgets)* Add replay_button widget
- *(runtime)* Emit queue and cooldown observability events
- *(widgets)* Add event_inspector composite widget
- *(script)* Emit script.exec and script.error events per RFC-031
- *(app)* Add EventFeed screen with filters and replay flow
- *(app)* Wire real EventLogRepo into EventBus at boot
- *(app)* Rewire TestTrigger to use EventBus::replay_and_publish

### 🚜 Refactor
- *(runtime)* [**breaking**] Rename EventBus::replay to lookup

### 🧪 Testing
- *(runtime)* Add replay correctness regression tests

## [0.1.0-alpha.7] - 2026-05-19
### ⚠️ BREAKING CHANGES
- **platform-core**: IntegrationStatus requires capability_flags() and header_actions()
- **platform-core**: HealthMetric loses sublabel/color; HealthValue replaces; IntegrationHealth adds stream()
- **types**: ExecutionContext.trigger_event_id replaced by metadata: ExecutionMetadata
- **platform-core**: IntegrationCatalog removed; replaced by IntegrationContent + DetailSection enum (8 variants)
- **platform-core**: QuickAction.payload removed; enabled, subaction_template, picker added; PickerKind enum with Copy+Hash added
- **obs**: ObsClient::connect now requires Arc<dyn EventPublisher> parameter
- **runtime**: ActionEngine now requires Option<Arc<dyn ObsSink>> as fourth argument to spawn_action_engine
- **types**: TriggerKind gains ObsSceneChanged variant; exhaustive matches must add the arm

### ⚙️ Miscellaneous Tasks
- *(workspace)* Update Cargo.lock
- *(deps)* Add futures-core to forge-platform-core lockfile
- *(deps)* Update Cargo.lock for forge-events dep in forge-obs
- Release

### 🐛 Bug Fixes
- *(obs)* Align scene event kinds with EventSource::Obs taxonomy

### 📚 Documentation
- *(readme)* Add dynamic release and activity badge block
- *(readme)* Refresh current status for alpha-7 OBS milestone
- *(release)* Release v0.1.0-alpha.7

### 🚀 Features
- *(obs)* Add forge-obs crate skeleton
- *(platform-core)* [**breaking**] Extend IntegrationStatus with capability flags
- *(types)* Add OBS sub-action variants and runtime stubs
- *(platform-core)* [**breaking**] Replace IntegrationHealth metrics with stream shape
- *(types)* [**breaking**] Add ExecutionMetadata enum to ExecutionContext
- *(platform-core)* [**breaking**] Replace IntegrationCatalog with DetailSection
- *(platform-core)* [**breaking**] Rework QuickAction shape and add PickerKind
- *(obs)* Define ObsSink and ObsSource traits
- *(widgets)* Add integration_header_card widget
- *(obs)* Implement ObsClient connect with challenge-response auth
- *(widgets)* Add integration_health_grid widget
- *(obs)* Add reconnect with exponential backoff and jitter
- *(obs)* Impl IntegrationStatus for ObsClient
- *(obs)* Impl IntegrationHealth with stream-based deltas
- *(widgets)* Add integration_content_renderer dispatcher
- *(obs)* Impl IntegrationContent with scenes and sources
- *(obs)* Impl QuickActions with 4 actions and pickers
- *(widgets)* Add integration_quick_actions_grid widget
- *(obs)* Impl ObsSink methods via obws API calls
- *(app)* Add IntegrationDetail generic screen
- *(obs)* [**breaking**] Map obws events to forge bus EventSource::Obs
- *(app)* Add StreamApps landing screen with OBS card
- *(runtime)* [**breaking**] Wire OBS sub-action runners to ObsSink
- *(widgets)* Add full-screen picker_modal widget
- *(app)* Wire onboarding ConnectObs step to real flow
- *(types)* [**breaking**] Add Trigger::ObsSceneChanged variant and evaluator
- *(app)* Boot ObsClient and populate IntegrationDetail state
- *(app)* Wire QuickAction picker to SubAction enqueue and toast

### 🛠️ Build
- Remove redundant token-redaction job from pr and nightly
- *(manual)* Dedupe artifact upload via runner.os ternary
- *(nightly)* Use gh api for commit check instead of full checkout
- *(nightly)* Add explicit should_run guard to test job

### 🧪 Testing
- *(obs)* Add backoff monotonicity and reconnect-supervisor stub
- *(runtime)* Add OBS sub-action delegation regression with RecordingSink
- *(runtime)* Add QuickAction vs SubAction equivalence and event-kind regression

## [0.1.0-alpha.6] - 2026-05-18
### ⚠️ BREAKING CHANGES
- **types**: VariantKind::color() removed — use forge_widgets::variant_kind_color(kind, palette) instead
- **storage**: ScriptRecord.source_code renamed to body; description removed; contract: ScriptContract and body_hash: String added; upsert renamed to save.
- **script**: Engine::with_config now stores wall_timer as field; Engine struct is no longer Send (was already not Send due to rhai::Engine).
- **runtime**: dispatch signature gains registry param; bus changed to &Arc<EventBus>, dp to Arc<dyn DataProvider>
- **runtime**: spawn_action_engine now requires Arc<ScriptRegistry>

### ⚙️ Miscellaneous Tasks
- *(release)* Release v0.1.0-alpha.6
- Release

### 🐛 Bug Fixes
- Remove stage-marker strings from docs and error messages
- *(script)* Use Engine::new_raw with explicit packages and sleep budget

### 🚀 Features
- *(storage)* [**breaking**] Add migration 0004 and ScriptContract to ScriptRepo
- *(script)* [**breaking**] Add ForgeApi god-object with sandbox limits
- *(script)* Add doc-comment contract parser and scope builder
- *(runtime)* Add ScriptRegistry with hot-reload
- *(runtime)* [**breaking**] Add RunScript sub-action runner with registry lookup
- *(widgets)* Add console widget with typed prefix levels
- *(widgets)* Add code_editor wrapper with line numbers
- *(app)* Build ScriptEditor 3-pane screen
- *(runtime)* [**breaking**] Wire ScriptRegistry into ActionEngine for RunScript

### 🚜 Refactor
- *(types)* [**breaking**] Move VariantKind to forge-types from forge-widgets

### 🛠️ Build
- *(release)* Allow dirty release.yml for intentional manual deltas

### 🧪 Testing
- *(runtime)* Add ignored regression for RunScript wiring gap in ActionEngine

## [0.1.0-alpha.5] - 2026-05-18
### ⚠️ BREAKING CHANGES
- **runtime**: SubActionSpec gets 3 new variants — match arms in user code must be exhaustive
- **widgets**: forge-widgets now depends on forge-types

### ⚙️ Miscellaneous Tasks
- Release

### 🎨 Styling
- *(cliff)* Adds fix for typo in commit history

### 🚀 Features
- *(app)* Rebuild Hub screen per design mockup
- *(widgets)* Add title_bar_v2 breadcrumb with status pills
- *(widgets)* Add sidebar_v2 with nested groups and status dots
- *(app)* Rebuild Home content per v2 and wire chrome v2
- *(storage)* Wire globals reads/writes counters and add incr
- *(storage)* Add GlobalTransit, GlobalsExport and export_all
- *(runtime)* [**breaking**] Add globals sub-action runners and interpolation hook
- *(widgets)* [**breaking**] Add Tier 1.5 data widgets for globals editor
- *(app)* Build Globals screen with filter search and table
- *(app)* Add Variant editor modal for globals create and edit
- *(app)* Wire globals JSON export to native file dialog

### 🚜 Refactor
- *(app)* Rename Screen::Hub to Screen::Home

### 🧪 Testing
- *(runtime)* Assert interpolation increments globals reads counter

## [0.1.0-alpha.4] - 2026-05-18
### ⚠️ BREAKING CHANGES
- **paths**: data path on Windows now %APPDATA%\icesqueez\forge\data\, on macOS ~/Library/Application Support/com.icesqueez.forge/. Linux unchanged.
- **storage**: repo traits now return forge_types domain types; DataProvider gains 5 accessor methods replacing supertrait composition for those repos
- **twitch**: ChatSendBridge::spawn now takes Arc<dyn CredentialsRepo>

### ⚙️ Miscellaneous Tasks
- Release

### 🐛 Bug Fixes
- *(paths)* Use BaseDirs to drop owner segment from Windows path

### 📚 Documentation
- *(release)* Release v0.1.0-alpha.4

### 🚀 Features
- *(paths)* [**breaking**] Add cross-platform ProjectDirs helper and migrate call-sites
- *(types)* Add Action Trigger Command Queue SubAction primitives
- *(storage)* [**breaking**] Replace ActionRepo/TriggerRepo/CommandRepo/QueueRepo/HistoryRepo with domain types
- *(runtime)* Add ActionEngine with sub-action dispatch loop
- *(runtime)* Add QueueScheduler with pause and concurrency control
- *(runtime)* Add SendChat Delay SetGlobal sub-action runners
- *(runtime)* Add CommandParser for chat-message dispatch
- *(widgets)* Add actions editor widget family
- *(app)* Spawn ActionEngine Scheduler CommandParser on boot
- *(app)* Build Actions screen with tree pane and detail view
- *(app)* Add Add Action modal and create-action flow
- *(app)* Add Add Trigger modal with kind picker and config form
- *(app)* Add Add Sub-Action modal and remove button
- *(twitch)* Bridge chat.send.request events to Helix send

### 🚜 Refactor
- *(twitch)* [**breaking**] Hide SqliteBackend behind CredentialsRepo trait
- Strip stage refs from docs and drop unused import stub

### 🛠️ Build
- *(github)* Fix cargo dist
- *(github)* Undo running release on pull-request

### 🧪 Testing
- *(app)* Add end-to-end action pipeline causation test

## [0.1.0-alpha.3] - 2026-05-17
### ⚠️ BREAKING CHANGES
- **twitch**: TwitchChat / ChatSession / send_chat no longer take reqwest::Client parameter

### ⚙️ Miscellaneous Tasks
- *(cargo)* Cleanup
- Release

### 🐛 Bug Fixes
- *(app)* Wire user_info into credentials and chat operations
- *(app)* Bypass keyring in test helpers via open_with_key

### 📚 Documentation
- *(release)* Release v0.1.0-alpha.3

### 🚀 Features
- *(runtime)* Add EventBus with broadcast and bounded replay buffer
- *(twitch)* Add chat ingestion via EventSub and send-chat via Helix
- *(widgets)* Add chat row input bar and filter chip widgets
- *(app)* Wire LiveChat screen with EventBus subscription
- *(app)* Add Settings Platforms screen with Reconnect button
- *(twitch)* Add fetch_user_info via Helix GET users endpoint

### 🚜 Refactor
- *(twitch)* [**breaking**] Hide reqwest behind chat module internals
- *(events)* Remove dead EventBus trait and async-trait dep

### 🛠️ Build
- Drop redundant Swatinem cache step (setup-rust-toolchain handles it)
- Fix PR concurrency group and enable fail-fast on test matrix
- *(manual)* Tighten upload-artifact paths to exact binary names
- *(release)* Split build into per-OS matrix and download-merge publish

### 🧪 Testing
- *(twitch)* Add token redaction CI gate per RFC-011 qa concern
- *(app)* Add livechat end-to-end integration test

## [0.1.0-alpha.2] - 2026-05-17
### ⚠️ BREAKING CHANGES
- **widgets**: LoomPalette adds surface_overlay field
- **widgets**: Spacing scale + Density::Spacious rename + new Radius/BorderWidth/FontSize tokens
- **widgets**: onboarding widget signatures rebuilt — see DESIGN_AUDIT.md
- **oauth**: DeviceCodePoller methods no longer take reqwest::Client parameter

### ⚙️ Miscellaneous Tasks
- Rename project loom to forge across workspace
- Add MIT and Apache-2.0 dual license files
- *(github)* Add issue templates and pull request template
- Remove docs/ — CHANGELOG.md is the canonical release log
- Release

### 🐛 Bug Fixes
- *(widgets)* Migrate to iced 0.14 API after dep bump
- *(storage)* Register keyring backend and fall back to file key
- *(storage)* Rename LOOM_CREDENTIAL_KEY_FILE env var to FORGE prefix
- *(storage)* Bypass keyring in tests via open_with_key

### 📚 Documentation
- *(readme)* Capitalize Forge in acknowledgements sentence
- *(readme)* Add known limitations section for twitch client id
- Add CODE_OF_CONDUCT CONTRIBUTING and SECURITY policy
- *(readme)* Fix path to LICENSE
- *(release)* Release v0.1.0-alpha.2
- *(release)* Release v0.1.0-alpha.2

### 🚀 Features
- *(oauth)* Add DeviceCodePoller state machine with slow-down
- *(twitch)* Bootstrap loom-platform-twitch with device-code auth
- *(widgets)* Add onboarding widget family for first-run flow
- *(app)* Add OnboardingState and Welcome screen scaffold
- *(app)* Build ConnectPlatform screen with 4-card picker
- *(app)* Add ConnectObs StarterPack Ready onboarding screens
- *(app)* Persist onboarding_completed flag on finish or skip
- *(twitch)* Add client_id resolver with env and option_env
- *(app)* Wire DeviceCodeFlow screen with twitch oauth
- *(app)* Persist and resume last_onboarding_step across restarts

### 🚜 Refactor
- *(widgets)* [**breaking**] Fix theme background and add surface_overlay token
- *(widgets)* [**breaking**] Rebuild token scale with html-observed values
- *(widgets)* Rebuild button styles to match design source
- *(widgets)* Rebuild card styles to match design source
- *(widgets)* Align sidebar toolbar title-bar with design
- *(widgets)* Style text-input search-input and select
- *(widgets)* [**breaking**] Rewrite onboarding family to match mockups
- *(widgets)* Style section headers and add expandable variant
- *(widgets)* Rename LoomPalette to ForgePalette
- *(oauth)* [**breaking**] Hide reqwest behind DeviceCodePoller internals

### 🛠️ Build
- Split lint/test jobs, add audit, least-privilege perms
- Restore action version tags from dependabot bumps
- Inject FORGE_TWITCH_CLIENT_ID secret into release builds
- Add timeout-minutes guard on test jobs

## [0.1.0-alpha.1] - 2026-05-16
### ⚙️ Miscellaneous Tasks
- *(workspace)* Add cross-platform .gitignore
- *(workspace)* Bootstrap alpha-1 10-crate skeleton
- *(deps)* Bump softprops/action-gh-release from 2 to 3 (#2)
- *(deps)* Bump actions/upload-artifact from 4 to 7 (#3)
- *(deps)* Bump actions/checkout from 4 to 6 (#4)
- *(deps)* Bump iced from 0.13.1 to 0.14.0 (#5)
- *(deps)* Bump axum from 0.7.9 to 0.8.9 (#7)
- *(deps)* Bump tokio-tungstenite from 0.24.0 to 0.29.0 (#9)
- *(deps)* Bump keyring from 3.6.3 to 4.0.1 (#6)
- *(deps)* Bump iced_fonts from 0.1.1 to 0.3.0 (#8)
- Release

### 🎨 Styling
- *(types)* Strip tautological doc comments
- *(events)* Strip doc-policy violations
- *(widgets)* Collapse multi-line doc comments on font helpers
- *(workspace)* Fix formating

### 🐛 Bug Fixes
- *(storage)* Land queue.rs to match lib.rs mod declaration

### 📚 Documentation
- *(readme)* Add project README and alpha-1 release notes
- *(release)* Release v0.1.0-alpha.1

### 🚀 Features
- *(types)* Seed loom-types with Variant value system
- *(events)* Seed loom-events with Event bus contract
- *(storage)* Add StorageError enum with typed variants
- *(globals)* Add GlobalsRepo trait with GlobalEntry type
- *(storage)* Add UserGlobalsRepo trait for per-broadcaster scope
- *(storage)* Add SettingsRepo trait with reserved-keys catalog
- *(storage)* Add ActionRepo trait with ActionRecord type
- *(storage)* Add TriggerRepo trait with TriggerRecord type
- *(storage)* Add CommandRepo trait with CommandRecord type
- *(storage)* Add ScriptRepo trait with ScriptRecord type
- *(storage)* Add CredentialsRepo trait with CredentialId type
- *(storage)* Add HistoryRepo trait with HistoryRecord type
- *(storage)* Add DataProvider super-trait composing 10 repos
- *(platforms)* Add PlatformError enum with typed variants
- *(rhai)* Add ScriptError enum with sandbox-aware variants
- *(server)* Add ServerError enum with auth and sandbox variants
- *(oauth)* Add AuthFlow enum for device-code and local-callback
- *(platforms)* Add PlatformCapabilities with Limited flag
- *(server)* Add bindable axum stub with ServerHandle
- *(rhai)* Add sandboxed Engine wrapper with op-limit config
- *(platforms)* Add ChatPlatform trait with ConnectionState
- *(platforms)* Add RateLimiter trait with outcome enum
- *(platforms)* Add IntegrationDetail page trait family
- *(storage)* Add sqlite migration 0001 with all alpha-1 tables
- *(widgets)* Add LoomPalette and design tokens for 3 themes
- *(globals)* Implement SQLite GlobalsRepo with telemetry
- *(widgets)* Add Tier 1 button family with iced 0.13 styling
- *(widgets)* Add Tier 1 status indicator family
- *(widgets)* Add Tier 1 card family with metric + hero cards
- *(app)* Add iced application shell with Screen enum router
- *(storage)* Implement SQLite action-engine quad repo impls
- *(storage)* Implement AES-GCM crypto + CredentialsRepo
- *(storage)* Implement SQLite ScriptRepo and migration 0003
- *(storage)* Implement SQLite HistoryRepo
- *(storage)* Add SqliteBackend with DataProvider impl
- *(widgets)* Add Tier 1 navigation family with sidebar
- *(widgets)* Add Tier 1 layout family with title bar
- *(widgets)* Add Tier 1 input family with search and select
- *(widgets)* Add Tier 1 sections and notifications family
- *(hub)* Wire sidebar navigation and Hub view layout
- *(settings)* Add Settings sub-screens and Onboarding routing
- *(app)* Wire SqliteBackend into boot with first-run routing
- *(runtime)* Add InMemoryEventBus and iced subscription bridge

### 🛠️ Build
- *(github)* Add pr.yml workflow with cross-platform matrix
- *(github)* Add nightly workflow and dependabot config
- *(release)* Add release.yml manual.yml and cargo-dist config

