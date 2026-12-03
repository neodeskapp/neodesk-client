# README pictures

The pictures in this folder are the screens the Flutter widget tests
render with example data, and a hero drawn from them. To take them again:

```sh
cd flutter
ND_SHOTS_DIR=/tmp/nd-shots flutter test test/nd/home_screens_test.dart test/nd/icons_screens_test.dart
cd ..
ND_SHOTS_DIR=/tmp/nd-shots PLAYWRIGHT_MODULE=<path to playwright> node docs/assets/readme/src/make.mjs
```

The tests need the generated bridge files in `flutter/lib/` (the
`bridge-artifact` of a Tests run). `make.mjs` needs Playwright with
Chromium; it is not a dependency of this repository.
