// "Share app activity with the server" (Settings, Security): the option
// telemetry-activity-enabled. The app shares activity only while it is Y
// (src/telemetry.rs), so the switch shows off until the person or the
// server's strategy turns it on.

const String kOptionShareAppActivity = 'telemetry-activity-enabled';

/// Whether the switch shows on for the option's [value].
bool appActivityShownOn(String value) => value == 'Y';

/// What the switch stores.
String appActivityValue(bool on) => on ? 'Y' : 'N';
