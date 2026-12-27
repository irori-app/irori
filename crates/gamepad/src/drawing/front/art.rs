//! Intrinsic SVG materials and local paths. All key paths are relative to their centres.

pub(super) const MATERIALS: &str = r##"<defs>
<radialGradient id="pearl" cx="43%" cy="30%" r="72%">
<stop offset="0%" stop-color="#ffffff"/>
<stop offset="24%" stop-color="#e8edf6"/>
<stop offset="52%" stop-color="#d1daea"/>
<stop offset="74%" stop-color="#b6c1d3"/>
<stop offset="90%" stop-color="#8d99ac"/>
<stop offset="100%" stop-color="#626d83"/>
</radialGradient>
<linearGradient id="whiteGrip" >
<stop offset="0%" stop-color="#818da4"/>
<stop offset="6%" stop-color="#bdc6d6"/>
<stop offset="17%" stop-color="#e5eaf4"/>
<stop offset="40%" stop-color="#f5f7fe"/>
<stop offset="79%" stop-color="#d8dfeb"/>
<stop offset="96%" stop-color="#acb6c5"/>
<stop offset="100%" stop-color="#8a95aa"/>
</linearGradient>
<linearGradient id="touch" x2="0" y2="1">
<stop offset="0%" stop-color="#ffffff"/>
<stop offset="7%" stop-color="#f4f6fa"/>
<stop offset="75%" stop-color="#e0e6ef"/>
<stop offset="98%" stop-color="#cdd7e5"/>
<stop offset="100%" stop-color="#9eabbd"/>
</linearGradient>
<linearGradient id="plastic" x2="0" y2="1">
<stop offset="0%" stop-color="#556077"/>
<stop offset="7%" stop-color="#384358"/>
<stop offset="41%" stop-color="#202938"/>
<stop offset="86%" stop-color="#0e1421"/>
<stop offset="100%" stop-color="#050810"/>
</linearGradient>
<radialGradient id="carbon" cx="43%" cy="30%" r="72%">
<stop offset="0%" stop-color="#465063"/>
<stop offset="36%" stop-color="#303948"/>
<stop offset="77%" stop-color="#1c2330"/>
<stop offset="100%" stop-color="#111621"/>
</radialGradient>
<linearGradient id="graphite" x2="0" y2="1">
<stop offset="0%" stop-color="#4e5866"/>
<stop offset="12%" stop-color="#383f4a"/>
<stop offset="80%" stop-color="#1e2430"/>
<stop offset="98%" stop-color="#0b1019"/>
<stop offset="100%" stop-color="#070b11"/>
</linearGradient>
<linearGradient id="grip" >
<stop offset="0%" stop-color="#121725"/>
<stop offset="9%" stop-color="#2e3746"/>
<stop offset="32%" stop-color="#424b59"/>
<stop offset="76%" stop-color="#202838"/>
<stop offset="100%" stop-color="#0b101b"/>
</linearGradient>
<linearGradient id="edge" x2="0" y2="1">
<stop offset="0%" stop-color="#0a0d16"/>
<stop offset="46%" stop-color="#272f3c"/>
<stop offset="100%" stop-color="#687386"/>
</linearGradient>
<linearGradient id="metal" x2="0" y2="1">
<stop offset="0%" stop-color="#909aab"/>
<stop offset="6%" stop-color="#464d5a"/>
<stop offset="42%" stop-color="#242933"/>
<stop offset="97%" stop-color="#0c1018"/>
<stop offset="100%" stop-color="#07090e"/>
</linearGradient>
<radialGradient id="rubber" cx="43%" cy="30%" r="72%">
<stop offset="0%" stop-color="#141922"/>
<stop offset="40%" stop-color="#202732"/>
<stop offset="83%" stop-color="#323c4c"/>
<stop offset="100%" stop-color="#1a1f2a"/>
</radialGradient>
<linearGradient id="glass" x2="0" y2="1">
<stop offset="0%" stop-color="#929aaa"/>
<stop offset="17%" stop-color="#3a4253"/>
<stop offset="52%" stop-color="#1b2230"/>
<stop offset="88%" stop-color="#121725"/>
<stop offset="100%" stop-color="#0b0f18"/>
</linearGradient>
<linearGradient id="whiteKey" x2="0" y2="1">
<stop offset="0%" stop-color="#ffffff"/>
<stop offset="33%" stop-color="#e8edf7"/>
<stop offset="82%" stop-color="#cdd7e5"/>
<stop offset="100%" stop-color="#929eb0"/>
</linearGradient>
<linearGradient id="led" x2="0" y2="1">
<stop offset="0%" stop-color="#2058ff"/>
<stop offset="44%" stop-color="#54e3ff"/>
<stop offset="78%" stop-color="#56caff"/>
<stop offset="100%" stop-color="#1575ff"/>
</linearGradient>
<pattern id="dots" patternUnits="userSpaceOnUse" width="5" height="5">
<circle cx="2" cy="2" r=".82" fill="#39465d" opacity=".24"/>
</pattern>
<pattern id="knurl" patternUnits="userSpaceOnUse" width="6" height="6">
<path d="M0 0L6 6M0 6L6 0" stroke="#020913" stroke-width="1" opacity=".25"/>
</pattern>
</defs>"##;

pub(super) const DUALSENSE: &str = r##"<path d="M320 64 C240 64 181 53 127 60 Q72 61 53 149 L102 338 L164 288 C192 281 193 318 247 302 Q320 293 393 302 C447 318 448 281 476 288 L538 338 L587 149 Q568 61 513 60 C459 53 400 64 320 64Z" fill="url(#plastic)" stroke="#0c101a" stroke-width="3"/>
<path d="M167 244 C128 315 120 364 69 390 Q46 398 36 385 L45 247Z" fill="url(#graphite)" stroke="#060d18" stroke-width="3"/>
<path d="M202 62 C152 56 108 52 83 78 C51 110 27 195 15 284 C6 357 24 393 55 394 C76 393 93 365 117 324 C142 282 151 288 170 282 C158 240 174 212 215 182 Q228 173 222 148 L209 85 Q206 70 202 62Z" fill="url(#whiteGrip)" stroke="#9eabba" stroke-width="1.7"/>
<path d="M202 62 C152 56 108 52 83 78 C51 110 27 195 15 284 C6 357 24 393 55 394 C76 393 93 365 117 324 C142 282 151 288 170 282 C158 240 174 212 215 182 Q228 173 222 148 L209 85 Q206 70 202 62Z" fill="url(#pearl)" opacity=".7"/>
<path d="M24 252 Q44 115 86 79 Q107 54 199 64" fill="none" stroke="#fff" opacity=".82" stroke-width="3"/>
<path d="M54 392 C101 365 108 283 168 280 C158 234 181 207 213 184 C135 226 125 270 106 309 Q79 371 54 392Z" fill="#5f728f" opacity=".13"/>
<path d="M61 391 C89 373 107 333 123 308 Q137 287 170 282 C158 242 177 208 216 182 Q226 176 224 162" fill="none" stroke="#f9fbff" stroke-width="2" opacity=".7"/>
<path d="M210 78 L228 154 Q230 166 242 169" stroke="#2051ff" stroke-width="8" fill="none"/>
<path d="M210 78 L228 154 Q230 166 242 169" stroke="url(#led)" stroke-width="4" fill="none"/>
<g transform="translate(640 0) scale(-1 1)">
<path d="M167 244 C128 315 120 364 69 390 Q46 398 36 385 L45 247Z" fill="url(#graphite)" stroke="#060d18" stroke-width="3"/>
<path d="M202 62 C152 56 108 52 83 78 C51 110 27 195 15 284 C6 357 24 393 55 394 C76 393 93 365 117 324 C142 282 151 288 170 282 C158 240 174 212 215 182 Q228 173 222 148 L209 85 Q206 70 202 62Z" fill="url(#whiteGrip)" stroke="#9eabba" stroke-width="1.7"/>
<path d="M202 62 C152 56 108 52 83 78 C51 110 27 195 15 284 C6 357 24 393 55 394 C76 393 93 365 117 324 C142 282 151 288 170 282 C158 240 174 212 215 182 Q228 173 222 148 L209 85 Q206 70 202 62Z" fill="url(#pearl)" opacity=".7"/>
<path d="M24 252 Q44 115 86 79 Q107 54 199 64" fill="none" stroke="#fff" opacity=".82" stroke-width="3"/>
<path d="M54 392 C101 365 108 283 168 280 C158 234 181 207 213 184 C135 226 125 270 106 309 Q79 371 54 392Z" fill="#5f728f" opacity=".13"/>
<path d="M61 391 C89 373 107 333 123 308 Q137 287 170 282 C158 242 177 208 216 182 Q226 176 224 162" fill="none" stroke="#f9fbff" stroke-width="2" opacity=".7"/>
<path d="M210 78 L228 154 Q230 166 242 169" stroke="#2051ff" stroke-width="8" fill="none"/>
<path d="M210 78 L228 154 Q230 166 242 169" stroke="url(#led)" stroke-width="4" fill="none"/>
</g>
<path id="touchpad" d="M224 73 Q216 73 218 83 L235 154 Q237 164 249 164 H391 Q403 164 405 154 L422 83 Q424 73 416 73 Z" fill="url(#touch)" stroke="#090e16" stroke-width="3"/>
<path d="M224 73 Q216 73 218 83 L235 154 Q237 164 249 164 H391 Q403 164 405 154 L422 83 Q424 73 416 73 Z" fill="url(#dots)" opacity=".54"/>
<path d="M221 82 Q219 76 228 76 H412 Q420 76 419 82" fill="none" stroke="white" stroke-width="2.4"/>
<circle cx="300" cy="180" r="2.1" fill="#050812" stroke="#424c5e" stroke-width=".9"/>
<circle cx="308" cy="180" r="2.1" fill="#050812" stroke="#424c5e" stroke-width=".9"/>
<circle cx="316" cy="180" r="2.1" fill="#050812" stroke="#424c5e" stroke-width=".9"/>
<circle cx="324" cy="180" r="2.1" fill="#050812" stroke="#424c5e" stroke-width=".9"/>
<circle cx="332" cy="180" r="2.1" fill="#050812" stroke="#424c5e" stroke-width=".9"/>
<circle cx="340" cy="180" r="2.1" fill="#050812" stroke="#424c5e" stroke-width=".9"/>
<circle cx="296" cy="187" r="2.1" fill="#050812" stroke="#424c5e" stroke-width=".9"/>
<circle cx="304" cy="187" r="2.1" fill="#050812" stroke="#424c5e" stroke-width=".9"/>
<circle cx="312" cy="187" r="2.1" fill="#050812" stroke="#424c5e" stroke-width=".9"/>
<circle cx="320" cy="187" r="2.1" fill="#050812" stroke="#424c5e" stroke-width=".9"/>
<circle cx="328" cy="187" r="2.1" fill="#050812" stroke="#424c5e" stroke-width=".9"/>
<circle cx="336" cy="187" r="2.1" fill="#050812" stroke="#424c5e" stroke-width=".9"/>
<circle cx="344" cy="187" r="2.1" fill="#050812" stroke="#424c5e" stroke-width=".9"/>
<circle cx="300" cy="194" r="2.1" fill="#050812" stroke="#424c5e" stroke-width=".9"/>
<circle cx="308" cy="194" r="2.1" fill="#050812" stroke="#424c5e" stroke-width=".9"/>
<circle cx="316" cy="194" r="2.1" fill="#050812" stroke="#424c5e" stroke-width=".9"/>
<circle cx="324" cy="194" r="2.1" fill="#050812" stroke="#424c5e" stroke-width=".9"/>
<circle cx="332" cy="194" r="2.1" fill="#050812" stroke="#424c5e" stroke-width=".9"/>
<circle cx="340" cy="194" r="2.1" fill="#050812" stroke="#424c5e" stroke-width=".9"/>
<rect x="305" y="262" width="30" height="9" rx="4.5" fill="url(#metal)" stroke="#060a10" stroke-width="2"/>
<path d="M314 266 H326" stroke="#adb6c7" stroke-width="2" stroke-linecap="round"/>
<path d="M289 293 Q320 290 351 293" stroke="#465369" opacity=".65" fill="none" stroke-width="2"/>
<path d="M305 295 H335 V301 H305Z" fill="#060a10"/>
<circle cx="320" cy="297" r="4" stroke="#606e80" stroke-width="1.2" fill="#000"/>"##;

pub(super) const XBOX: &str = r##"<path d="M320 66 C237 70 179 45 112 64 C51 83 8 258 13 342 C15 390 45 399 67 393 C97 384 139 314 165 295 Q185 278 229 280 H411 Q455 278 475 295 C501 314 543 384 573 393 C595 399 625 390 627 342 C632 258 589 83 528 64 C461 45 403 70 320 66Z" stroke="#697688" stroke-width="3" fill="url(#graphite)"/>
<path d="M320 66 C237 70 179 45 112 64 C51 83 8 258 13 342 C15 390 45 399 67 393 C97 384 139 314 165 295 Q185 278 229 280 H411 Q455 278 475 295 C501 314 543 384 573 393 C595 399 625 390 627 342 C632 258 589 83 528 64 C461 45 403 70 320 66Z" fill="url(#carbon)" opacity=".8"/>
<path d="M33 176 C21 255 103 319 166 293 C114 351 72 428 29 383 Q-5 349 33 176Z" stroke="#111722" stroke-width="2" fill="url(#grip)"/>
<path d="M33 176 C21 255 103 319 166 293 C114 351 72 428 29 383 Q-5 349 33 176Z" fill="url(#knurl)"/>
<path d="M53 149 Q70 91 102 75 Q132 55 198 64" fill="none" stroke="#a9b6cc" opacity=".36" stroke-width="3"/>
<g transform="translate(640 0) scale(-1 1)">
<path d="M33 176 C21 255 103 319 166 293 C114 351 72 428 29 383 Q-5 349 33 176Z" stroke="#111722" stroke-width="2" fill="url(#grip)"/>
<path d="M33 176 C21 255 103 319 166 293 C114 351 72 428 29 383 Q-5 349 33 176Z" fill="url(#knurl)"/>
<path d="M53 149 Q70 91 102 75 Q132 55 198 64" fill="none" stroke="#a9b6cc" opacity=".36" stroke-width="3"/>
</g>
<path d="M223 63 Q276 69 320 67 Q364 69 417 63 Q377 81 349 133 Q320 151 291 133 Q263 81 223 63Z" fill="url(#plastic)"/>
<path d="M218 63 Q259 76 290 132 Q320 153 350 132 Q381 76 422 63" stroke="#151b29" fill="none" stroke-width="2"/>
<path d="M262 276 H378" stroke="#848d9b" opacity=".18" stroke-width="2"/>
<rect x="299" y="279" width="42" height="6" rx="3" fill="#080c13"/>"##;

pub(super) const SWITCH: &str = r##"<path d="M320 66 C235 66 188 49 129 61 Q73 70 52 147 C3 319 14 389 61 395 Q96 399 132 335 C154 296 163 293 198 293 H442 C477 293 486 296 508 335 Q544 399 579 395 C626 389 637 319 588 147 Q567 70 511 61 C452 49 405 66 320 66Z" stroke="#697688" stroke-width="3" fill="url(#graphite)"/>
<path d="M320 66 C235 66 188 49 129 61 Q73 70 52 147 C3 319 14 389 61 395 Q96 399 132 335 C154 296 163 293 198 293 H442 C477 293 486 296 508 335 Q544 399 579 395 C626 389 637 319 588 147 Q567 70 511 61 C452 49 405 66 320 66Z" fill="url(#carbon)" opacity=".8"/>
<path d="M51 155 C35 222 106 275 167 297 C132 337 97 429 47 386 Q-4 354 51 155Z" stroke="#111722" stroke-width="2" fill="url(#grip)"/>
<path d="M51 155 C35 222 106 275 167 297 C132 337 97 429 47 386 Q-4 354 51 155Z" fill="url(#knurl)"/>
<path d="M53 149 Q70 91 102 75 Q132 55 198 64" fill="none" stroke="#a9b6cc" opacity=".36" stroke-width="3"/>
<g transform="translate(640 0) scale(-1 1)">
<path d="M51 155 C35 222 106 275 167 297 C132 337 97 429 47 386 Q-4 354 51 155Z" stroke="#111722" stroke-width="2" fill="url(#grip)"/>
<path d="M51 155 C35 222 106 275 167 297 C132 337 97 429 47 386 Q-4 354 51 155Z" fill="url(#knurl)"/>
<path d="M53 149 Q70 91 102 75 Q132 55 198 64" fill="none" stroke="#a9b6cc" opacity=".36" stroke-width="3"/>
</g>
<path d="M67 116 Q84 55 187 62" stroke="#a8b6cb" stroke-width="3" fill="none" opacity=".46"/>
<g transform="translate(640 0) scale(-1 1)">
<path d="M67 116 Q84 55 187 62" stroke="#a8b6cb" stroke-width="3" fill="none" opacity=".46"/>
</g>
<path d="M262 276 H378" stroke="#848d9b" opacity=".18" stroke-width="2"/>
<rect x="299" y="279" width="42" height="6" rx="3" fill="#080c13"/>"##;

pub(super) const STICK: &str = r##"<circle r="53" fill="url(#edge)" stroke="#0a0f19" stroke-width="1.5"/>
<circle r="48" fill="#050812" stroke="#39475d" stroke-width="1.5"/>
<circle r="43" fill="url(#carbon)"/>
<circle cy="3" r="37" fill="#05090f"/>
<circle r="37" fill="url(#metal)" stroke="#121824" stroke-width="2"/>
<circle r="33.8" stroke="#a1abba" stroke-opacity=".48" stroke-dasharray="1.1 2.3" stroke-width="3" fill="none"/>
<circle r="30" fill="url(#rubber)" stroke="#070c15" stroke-width="1.5"/>
<path d="M-23 17 Q0 40 23 17" stroke="#a7b2c7" stroke-width="2" fill="none" opacity=".28"/>"##;

pub(super) const DISH: &str = r##"<circle r="56" fill="url(#edge)" stroke="#0a0e17" stroke-width="2"/>
<circle r="52" fill="#080d15"/>
<path d="M-20 -48 H20 L48 -20 V20 L20 48 H-20 L-48 20 V-20Z" fill="url(#metal)" stroke="#4f5969" stroke-linejoin="round" stroke-width="1.8"/>
<path d="M-18 -46 L-14 -15 L-46 -18Z M18 -46 L14 -15 L46 -18Z" fill="#778291" opacity=".55"/>
<path d="M-18 46 L-14 15 L-46 18Z M18 46 L14 15 L46 18Z" fill="#060812" opacity=".72"/>
<rect x="-16" y="-16" width="32" height="32" fill="url(#rubber)"/>"##;

pub(super) const CROSS: &str = r##"<path d="M-19 -53 H19 V-19 H53 V19 H19 V53 H-19 V19 H-53 V-19 H-19Z" fill="url(#edge)" stroke="#0a0e17" stroke-width="3" stroke-linejoin="round"/>
<path d="M-16 -49 H16 V-16 H49 V16 H16 V49 H-16 V16 H-49 V-16 H-16Z" fill="url(#graphite)" stroke="#657080" stroke-width="1.8" stroke-linejoin="round"/>
<circle r="11" fill="url(#rubber)" stroke="#0e131f" stroke-width="1.4"/>"##;

pub(super) const ARROW: &str = r##"<path d="M-19 -14 Q-19 -21 -12 -21 H12 Q19 -21 19 -14 V7 Q19 11 14 15 L5 23 Q0 27 -5 23 L-14 15 Q-19 11 -19 7Z" fill="#090d15" stroke="#9ba5b6" stroke-width="2"/>
<path d="M-16 -14 Q-16 -18 -11 -18 H11 Q16 -18 16 -14 V6 Q16 9 13 11 L3 20 Q0 22 -3 20 L-13 11 Q-16 9 -16 6Z" fill="url(#whiteKey)" stroke="#e6ebf3"/>
<path d="M0 -10 L9 1 H-9Z" fill="#43526a" stroke="#43526a" stroke-linejoin="round" stroke-width="1.6"/>"##;

pub(super) const DISH_ARM: &str = r##"<path d="M-19 -17 H19 L14 17 H-14Z" fill="url(#graphite)"/>
<path d="M-8 2 L0 -6 L8 2" fill="none" stroke="#d1dbe6" stroke-linecap="round" stroke-linejoin="round" stroke-width="3.8"/>"##;

pub(super) const CROSS_ARM: &str = r##"<path d="M-15 -18 H15 V14 H-15Z" fill="#272d39"/>
<path d="M-8 2 L0 -6 L8 2" fill="none" stroke="#d1dbe6" stroke-linecap="round" stroke-linejoin="round" stroke-width="3.8"/>"##;

pub(super) const TRIGGER: &str = r##"<path d="M-43 14 L-40 -2 Q-37 -17 -18 -17 H18 Q37 -17 40 -2 L43 14Z" fill="url(#metal)" stroke="#737f91" stroke-width="1.6"/>"##;

pub(super) const BUMPER: &str = r##"<path d="M-60 17 Q-57 -14 -32 -16 Q0 -21 46 -15 Q59 -13 61 17 Q8 10 -60 17Z" fill="url(#metal)" stroke="#737f91" stroke-width="1.6"/>"##;

pub(super) const PEARL_KEY: &str = r##"<circle r="26.5" cy="1" fill="url(#edge)" stroke="#a2aec1" stroke-width="1.5"/>
<circle r="24" fill="#060c19"/>
<circle r="22" fill="url(#whiteKey)" stroke="#c3ccda" stroke-width="2"/>
<path d="M-15 -11 Q0 -27 15 -11" stroke="white" opacity=".48" stroke-width="2" stroke-linecap="round" fill="none"/>"##;

pub(super) const DARK_KEY: &str = r##"<circle r="26.5" cy="1" fill="url(#edge)" stroke="#222b3a" stroke-width="1.5"/>
<circle r="24" fill="#060c19"/>
<circle r="22" fill="url(#glass)" stroke="#0e131e" stroke-width="2"/>
<path d="M-15 -11 Q0 -27 15 -11" stroke="white" opacity=".48" stroke-width="2" stroke-linecap="round" fill="none"/>"##;

pub(super) const PS_SELECT: &str = r##"<g transform="scale(1 1)">
<rect x="-16" y="-26" width="32" height="52" rx="16" fill="#070c15" stroke="#b4bece" stroke-width="1.8"/>
<rect x="-13" y="-23" width="26" height="46" rx="13" fill="url(#metal)"/>
<path d="M-7 -3L-3 -7M0 -4V-10M7 -3L3 -7" fill="none" stroke="#f4f8ff" stroke-width="2.5" stroke-linecap="round"/>
</g>"##;

pub(super) const PS_START: &str = r##"<g transform="scale(1 1)">
<rect x="-16" y="-26" width="32" height="52" rx="16" fill="#070c15" stroke="#b4bece" stroke-width="1.8"/>
<rect x="-13" y="-23" width="26" height="46" rx="13" fill="url(#metal)"/>
<path d="M-7 -6H7 M-7 0H7 M-7 6H7" fill="none" stroke="#f4f8ff" stroke-width="2.5" stroke-linecap="round"/>
</g>"##;

pub(super) const PS_GUIDE: &str = r##"<g transform="scale(1 1)">
<rect x="-26" y="-26" width="52" height="52" rx="26" fill="#070c15" stroke="#485265" stroke-width="1.8"/>
<rect x="-23" y="-23" width="46" height="46" rx="23" fill="url(#metal)"/>
</g>"##;

pub(super) const XBOX_SELECT: &str = r##"<g transform="scale(1 0.86)">
<rect x="-23" y="-26" width="46" height="52" rx="23" fill="#070c15" stroke="#485265" stroke-width="1.8"/>
<rect x="-20" y="-23" width="40" height="46" rx="20" fill="url(#metal)"/>
<path d="M-5 -3H8V7H-5Z M-8 2H-10V-8H3V-6" fill="none" stroke="#f4f8ff" stroke-width="2.5" stroke-linecap="round"/>
</g>"##;

pub(super) const XBOX_START: &str = r##"<g transform="scale(1 0.86)">
<rect x="-23" y="-26" width="46" height="52" rx="23" fill="#070c15" stroke="#485265" stroke-width="1.8"/>
<rect x="-20" y="-23" width="40" height="46" rx="20" fill="url(#metal)"/>
<path d="M-8 -6H8 M-8 0H8 M-8 6H8" fill="none" stroke="#f4f8ff" stroke-width="2.5" stroke-linecap="round"/>
</g>"##;

pub(super) const XBOX_GUIDE: &str = r##"<g transform="scale(1 1)">
<rect x="-26" y="-26" width="52" height="52" rx="26" fill="#070c15" stroke="#485265" stroke-width="1.8"/>
<rect x="-23" y="-23" width="46" height="46" rx="23" fill="url(#whiteKey)"/>
<path d="M-12 -13 Q-8 -17 0 -11 Q8 -17 12 -13 Q7 -11 4 -7 Q15 5 14 11 Q9 4 0 -2 Q-9 4 -14 11 Q-15 5 -4 -7 Q-7 -11 -12 -13" fill="#172237"/>
</g>"##;

pub(super) const SWITCH_SELECT: &str = r##"<g transform="scale(1 0.86)">
<rect x="-23" y="-26" width="46" height="52" rx="23" fill="#070c15" stroke="#485265" stroke-width="1.8"/>
<rect x="-20" y="-23" width="40" height="46" rx="20" fill="url(#metal)"/>
<path d="M-7 0H7" fill="none" stroke="#f4f8ff" stroke-width="4" stroke-linecap="round"/>
</g>"##;

pub(super) const SWITCH_START: &str = r##"<g transform="scale(1 0.86)">
<rect x="-23" y="-26" width="46" height="52" rx="23" fill="#070c15" stroke="#485265" stroke-width="1.8"/>
<rect x="-20" y="-23" width="40" height="46" rx="20" fill="url(#metal)"/>
<path d="M-7 0H7 M0 -7V7" fill="none" stroke="#f4f8ff" stroke-width="4" stroke-linecap="round"/>
</g>"##;

pub(super) const SWITCH_GUIDE: &str = r##"<g transform="scale(1 1)">
<rect x="-26" y="-26" width="52" height="52" rx="26" fill="#070c15" stroke="#485265" stroke-width="1.8"/>
<rect x="-23" y="-23" width="46" height="46" rx="23" fill="url(#metal)"/>
<path d="M-13 0 L0 -12 L13 0 H10 V10 H-10 V0Z" fill="#f5f8ff"/>
<rect x="-3" y="2" width="6" height="9" fill="#263244"/>
</g>"##;
