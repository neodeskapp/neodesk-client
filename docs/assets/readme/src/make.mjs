// Builds the README's pictures in docs/assets/readme/ from the screens the
// Flutter widget tests render:
//
//   cd flutter && ND_SHOTS_DIR=/tmp/nd-shots flutter test test/nd/home_screens_test.dart test/nd/icons_screens_test.dart
//   ND_SHOTS_DIR=/tmp/nd-shots PLAYWRIGHT_MODULE=<path to playwright> node docs/assets/readme/src/make.mjs
//
// The tests need the generated bridge files (flutter/lib/generated_bridge*.dart,
// from a Tests run's bridge-artifact) and write each screen at 2x with
// example data. The script copies NeoDesk Desktop's Home and the file
// transfer as they are, and draws the hero: the logo's shapes behind Home,
// next to the headline, 1280 by 600 at 2x. Everything comes in dark and light.
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath, pathToFileURL } from 'node:url';

const src = path.dirname(fileURLToPath(import.meta.url));
const out = path.resolve(src, '..');
const repo = path.resolve(src, '../../../..');
const shots = process.env.ND_SHOTS_DIR;
if (!shots || !process.env.PLAYWRIGHT_MODULE) {
	console.error('Set ND_SHOTS_DIR (the rendered screens) and PLAYWRIGHT_MODULE');
	process.exit(2);
}
const require = createRequire(import.meta.url);
const { chromium } = require(process.env.PLAYWRIGHT_MODULE);
const url = (p) => pathToFileURL(p).href;
const fonts = path.join(repo, 'flutter/assets/fonts');

const THEMES = {
	dark: { bg: '#141616', text: '#e4e7e7', muted: '#a3abad', rule: '#2c3131', sq: '#58a6ff', ci: '#a3e635', ov: '#3fd0c4', lime: '#a3e635' },
	light: { bg: '#ffffff', text: '#1b1e1f', muted: '#566064', rule: '#dde1e2', sq: '#1f6feb', ci: '#4d8f06', ov: '#0f9e96', lime: '#3d7a06' }
};

function hero(t, theme) {
	const sq = [580, 150, 430];
	const ci = [1011, 110, 250];
	const rect = `x="${sq[0]}" y="${sq[1]}" width="${sq[2]}" height="${sq[2]}" rx="${sq[2] * 0.3125}"`;
	const circle = `cx="${ci[0]}" cy="${ci[1]}" r="${ci[2]}"`;
	return `<!doctype html><meta charset="utf-8"><style>
@font-face { font-family: "Funnel Display"; src: url("${url(path.join(fonts, 'FunnelDisplay-Bold.ttf'))}"); font-weight: 700; }
@font-face { font-family: "IBM Plex Sans"; src: url("${url(path.join(fonts, 'IBMPlexSans-Regular.ttf'))}"); font-weight: 400; }
* { box-sizing: border-box; margin: 0; }
html, body { width: 1280px; height: 600px; background: transparent; }
.card { position: relative; width: 1280px; height: 600px; overflow: hidden; border-radius: 4px; background: ${t.bg}; color: ${t.text}; font-family: "IBM Plex Sans", sans-serif; }
svg { position: absolute; inset: 0; }
.sq { fill: ${t.sq}; } .ci { fill: ${t.ci}; } .ov { fill: ${t.ov}; }
.shot { position: absolute; left: 640px; top: 200px; width: 913px; overflow: hidden; border: 1px solid ${t.rule}; border-radius: 4px; }
.shot img { display: block; width: 913px; }
.logo { position: absolute; left: 72px; top: 64px; height: 40px; }
h1 { position: absolute; left: 68px; top: 176px; width: 470px; font-family: "Funnel Display", sans-serif; font-weight: 700; font-size: 68px; letter-spacing: -0.045em; line-height: 0.94; }
p { position: absolute; left: 72px; top: 436px; width: 440px; font-size: 21px; line-height: 1.45; color: ${t.muted}; }
.lime { color: ${t.lime}; }
</style><div class="card">
<svg width="100%" height="100%"><defs><clipPath id="c"><circle ${circle}/></clipPath></defs><rect class="sq" ${rect}/><circle class="ci" ${circle}/><rect class="ov" ${rect} clip-path="url(#c)"/></svg>
<div class="shot"><img src="${url(path.join(shots, `client-home-default-${theme}.png`))}"></div>
<img class="logo" src="${url(path.join(src, `logo-on-${theme}.svg`))}">
<h1>The <span class="lime">desktop client</span> for your own server</h1>
<p>For Windows, macOS and Linux. It connects through your NeoDesk server and never through a public one.</p>
</div>`;
}

const browser = await chromium.launch();
try {
	for (const theme of ['dark', 'light']) {
		fs.copyFileSync(path.join(shots, `client-home-default-${theme}.png`), path.join(out, `screen-home-${theme}.png`));
		fs.copyFileSync(path.join(shots, `client-file-transfer-${theme}.png`), path.join(out, `screen-files-${theme}.png`));
		const page = await browser.newPage({ viewport: { width: 1280, height: 600 }, deviceScaleFactor: 2 });
		const file = path.join(src, '.tmp-hero.html');
		fs.writeFileSync(file, hero(THEMES[theme], theme));
		await page.goto(url(file));
		await page.evaluate(() => document.fonts.ready);
		await page.screenshot({ path: path.join(out, `hero-${theme}.png`), omitBackground: true });
		await page.close();
		fs.unlinkSync(file);
		console.log('wrote', theme);
	}
} finally {
	await browser.close();
}
