
import * as THREE from "./vendor/three.module.js";
import { t } from "./i18n.js";

const MAX_SPOTS = 20000;

const LEVEL_STEP = 0.5;

const CLIFF_TONE = 0x141c2e;

const WATER_LAND_TYPE = 2;

const LAND_RAMP = [
    [9, 20, 21],
    [14, 31, 28],
    [21, 44, 38],
    [30, 60, 50],
    [41, 78, 63],
    [54, 95, 76],
];

const WATER_RAMP = [
    [7, 28, 45],
    [15, 58, 82],
    [30, 96, 120],
];

const SHORE_SAND = [78, 72, 48];
const RAMP_TINT = [70, 92, 70];
const NEIGHBORS = [[1, 0], [-1, 0], [0, 1], [0, -1]];

const DECK_TONE = 0x4b5560;

const CATEGORY_SCALE = {
    Infantry: 0.3,
    Unit: 0.42,
    Aircraft: 0.36,
    Structure: 2.2,
};

const CATEGORY_HEIGHT = {
    Infantry: 0.45,
    Unit: 0.45,
    Aircraft: 0.175,
    Structure: 0.5,
};

const STRUCTURE_WASH = 0.28;

const MAX_CALLOUTS = 8;

const ISO_ELEVATION = Math.asin(0.5);

const ISO_AZIMUTH = Math.PI / 4;

const CAMERA_DISTANCE = 600;

const FIT = 0.88;

const MIN_MARKER_PX = 8.0;

const HOUSE_PALETTE = ["#8a94a3", "#b04aff", "#e8c34a", "#37e0b8", "#ff5555", "#4a9eff"];

const ORPHAN_COLOR = "#6b7a8c";

const CATEGORIES = ["Infantry", "Unit", "Aircraft", "Structure"];

function houseColor(house, index) {
    if (house?.color) {
        const [r, g, b] = house.color;
        return `rgb(${r},${g},${b})`;
    }
    return HOUSE_PALETTE[index % HOUSE_PALETTE.length];
}

function wash(color, amount) {
    const m = /rgba?\((\d+),\s*(\d+),\s*(\d+)/.exec(color) ||
        /^#([\da-f]{2})([\da-f]{2})([\da-f]{2})$/i.exec(color);
    if (!m)
        return color;
    const [r, g, b] = [1, 2, 3].map((group) => {
        const raw = m[group].length === 2 ? parseInt(m[group], 16) : Number(m[group]);
        return Math.round(raw + (255 - raw) * amount);
    });
    return `rgb(${r},${g},${b})`;
}
function clampInt(value, low, high) {
    return Math.min(Math.max(Math.floor(value), low), high);
}
function mixRgb(a, b, t) {
    const k = Math.min(1, Math.max(0, t));
    return [
        Math.round(a[0] + (b[0] - a[0]) * k),
        Math.round(a[1] + (b[1] - a[1]) * k),
        Math.round(a[2] + (b[2] - a[2]) * k),
    ];
}
function rampRgb(stops, t) {
    if (stops.length === 0)
        return [0, 0, 0];
    if (stops.length === 1)
        return stops[0];
    const x = Math.min(1, Math.max(0, t)) * (stops.length - 1);
    const index = Math.min(stops.length - 2, Math.floor(x));
    return mixRgb(stops[index], stops[index + 1], x - index);
}
function cssRgb(color) {
    return `rgb(${color[0]},${color[1]},${color[2]})`;
}

function toneByNormal(source, tone) {
    const geo = source.index ? source.toNonIndexed() : source;
    const normal = geo.getAttribute("normal");
    const count = normal.count;
    const colors = new Float32Array(count * 3);
    for (let i = 0; i < count; i++) {
        const ny = normal.getY(i);
        const shade = ny > 0.5 ? Math.min(1, tone + 0.22) : ny < -0.5 ? Math.max(0.12, tone - 0.34) : tone;
        colors[i * 3] = shade;
        colors[i * 3 + 1] = shade;
        colors[i * 3 + 2] = shade;
    }
    geo.setAttribute("color", new THREE.BufferAttribute(colors, 3));
    return geo;
}

function boxPart(w, h, d, y, tone) {
    const geo = new THREE.BoxGeometry(w, h, d);
    geo.translate(0, y, 0);
    return toneByNormal(geo, tone);
}

function boxAt(w, h, d, x, y, z, tone) {
    const geo = new THREE.BoxGeometry(w, h, d);
    geo.translate(x, y, z);
    return toneByNormal(geo, tone);
}

function cylinderPart(radiusTop, radiusBottom, height, y, tone, segments = 6) {
    const geo = new THREE.CylinderGeometry(radiusTop, radiusBottom, height, segments);
    geo.translate(0, y, 0);
    return toneByNormal(geo, tone);
}

function spherePart(radius, y, tone) {
    const geo = new THREE.IcosahedronGeometry(radius, 0);
    geo.translate(0, y, 0);
    return toneByNormal(geo, tone);
}

function roofPart(radius, height, y, tone) {
    const geo = new THREE.ConeGeometry(radius, height, 4);
    geo.rotateY(Math.PI / 4);
    geo.translate(0, y, 0);
    return toneByNormal(geo, tone);
}

function mergeParts(parts) {
    const position = [];
    const normal = [];
    const color = [];
    for (const part of parts) {
        const p = part.getAttribute("position");
        const n = part.getAttribute("normal");
        const c = part.getAttribute("color");
        for (let i = 0; i < p.count; i++) {
            position.push(p.getX(i), p.getY(i), p.getZ(i));
            normal.push(n.getX(i), n.getY(i), n.getZ(i));
            color.push(c.getX(i), c.getY(i), c.getZ(i));
        }
    }
    const geo = new THREE.BufferGeometry();
    geo.setAttribute("position", new THREE.Float32BufferAttribute(position, 3));
    geo.setAttribute("normal", new THREE.Float32BufferAttribute(normal, 3));
    geo.setAttribute("color", new THREE.Float32BufferAttribute(color, 3));
    return geo;
}

function categoryGeometry(category) {
    switch (category) {
        case "Infantry":

            return mergeParts([
                boxAt(0.09, 0.2, 0.1, -0.07, -0.34, 0.02, 0.58),
                boxAt(0.09, 0.2, 0.1, 0.07, -0.34, 0.02, 0.58),
                boxPart(0.24, 0.46, 0.2, -0.22, 0.78),
                spherePart(0.16, 0.12, 0.95),
                cylinderPart(0.18, 0.18, 0.08, 0.22, 0.5, 8),
                boxAt(0.06, 0.06, 0.46, 0.16, 0.02, 0.2, 0.4),
            ]);
        case "Unit":

            return mergeParts([
                boxAt(0.24, 0.26, 1.5, -0.42, -0.32, 0, 0.2),
                boxAt(0.24, 0.26, 1.5, 0.42, -0.32, 0, 0.2),
                boxPart(0.94, 0.32, 1.25, -0.13, 0.82),
                cylinderPart(0.32, 0.36, 0.28, 0.19, 0.98, 6),
                boxAt(0.1, 0.1, 0.8, 0, 0.22, 0.58, 0.5),
                boxAt(0.16, 0.08, 0.16, 0.18, 0.35, -0.14, 0.7),
            ]);
        case "Aircraft":

            return mergeParts([
                boxPart(0.34, 0.24, 1.5, -0.055, 0.9),
                boxPart(1.8, 0.07, 0.42, -0.02, 0.68),
                boxAt(0.7, 0.06, 0.3, 0, -0.02, -0.55, 0.62),
                boxAt(0.08, 0.4, 0.3, 0, 0.16, -0.55, 0.82),
                boxAt(0.2, 0.16, 0.22, 0, -0.02, 0.8, 0.95),
            ]);
        case "Structure":

            return mergeParts([
                boxPart(1.15, 0.24, 1.15, -0.38, 0.35),
                boxPart(0.92, 0.5, 0.92, -0.01, 0.8),
                roofPart(0.74, 0.32, 0.4, 0.6),
                boxAt(0.36, 0.35, 0.5, -0.34, -0.085, 0.26, 0.68),
                boxAt(0.3, 0.28, 0.04, 0, -0.12, 0.47, 0.22),
                boxAt(0.12, 0.24, 0.12, 0.26, 0.44, -0.26, 0.5),
            ]);
    }
}
export function createMap3D(canvas, calloutLayer) {
    let renderer;
    try {
        renderer = new THREE.WebGLRenderer({ canvas, antialias: true, alpha: true });
    }
    catch {

        return null;
    }
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));

    renderer.setClearColor(0x000000, 0);
    const scene = new THREE.Scene();
    const camera = new THREE.OrthographicCamera(-1, 1, 1, -1, 0.5, 4000);
    const orbit = { azimuth: ISO_AZIMUTH, elevation: ISO_ELEVATION, zoom: 1 };
    const orbitTarget = new THREE.Vector3();

    let extent = { w: 64, h: 64 };

    const view = { w: 64, h: 64, cx: 32, cz: 32 };
    let aspect = 1;

    let latestSnapshot = null;

    let framedToAction = false;
    let terrain = null;
    let minLevel = 0;



    scene.add(new THREE.AmbientLight(0xffffff, 0.82));


    scene.add(new THREE.HemisphereLight(0x9fd4ff, 0x071018, 0.32));
    const sun = new THREE.DirectionalLight(0xffffff, 1.2);
    sun.position.set(0.5, 1.0, 0.35);
    scene.add(sun);

    function sample(grid, rx, ry) {
        if (!terrain || !grid)
            return 0;
        const cx = clampInt(rx, 0, terrain.width - 1);
        const cy = clampInt(ry, 0, terrain.height - 1);
        return grid[cy * terrain.width + cx];
    }

    function levelAt(rx, ry) {
        return sample(terrain?.levels, rx, ry);
    }

    function landAt(rx, ry) {
        return sample(terrain?.land, rx, ry);
    }

    function slopeAt(rx, ry) {
        return sample(terrain?.slope, rx, ry);
    }

    function deckAt(rx, ry) {
        return sample(terrain?.deck, rx, ry);
    }

    function surfaceAt(rx, ry) {
        return (levelAt(rx, ry) + deckAt(rx, ry)) * LEVEL_STEP;
    }

    function decodeHex(hex, count) {
        const out = new Uint8Array(count);
        for (let i = 0; i < count; i++) {
            out[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16) || 0;
        }
        return out;
    }

    let plate = null;

    let plateMaterials = [];

    function makeGridTexture(w, h, focus) {
        const px = Math.max(2, Math.min(16, Math.floor(2048 / Math.max(w, h))));
        const sprite = document.createElement("canvas");
        sprite.width = Math.max(1, w * px);
        sprite.height = Math.max(1, h * px);
        const g = sprite.getContext("2d");
        if (!g)
            return new THREE.CanvasTexture(sprite);
        const waterAt = (rx, ry) => landAt(rx, ry) === WATER_LAND_TYPE;
        const inside = (rx, ry) => rx >= 0 && ry >= 0 && rx < w && ry < h;
        const hasLandNeighbor = (rx, ry) => {
            for (const [dx, dy] of NEIGHBORS) {
                const nx = rx + dx;
                const ny = ry + dy;
                if (inside(nx, ny) && !waterAt(nx, ny))
                    return true;
            }
            return false;
        };
        const hasWaterNeighbor = (rx, ry) => {
            for (const [dx, dy] of NEIGHBORS) {
                const nx = rx + dx;
                const ny = ry + dy;
                if (inside(nx, ny) && waterAt(nx, ny))
                    return true;
            }
            return false;
        };

        const waterBand = (rx, ry) => {
            for (const [dx, dy] of NEIGHBORS) {
                const nx = rx + dx;
                const ny = ry + dy;
                if (inside(nx, ny) && !waterAt(nx, ny))
                    return 2;
            }
            for (const [dx, dy] of NEIGHBORS) {
                const nx = rx + dx;
                const ny = ry + dy;
                if (inside(nx, ny) && waterAt(nx, ny) && hasLandNeighbor(nx, ny))
                    return 1;
            }
            return 0;
        };
        const inFocus = (rx, ry) => !focus ||
            (rx >= focus.minX && rx <= focus.maxX && ry >= focus.minZ && ry <= focus.maxZ);
        let minLand = 255;
        let maxLand = 0;
        for (let ry = 0; ry < h; ry++) {
            for (let rx = 0; rx < w; rx++) {
                if (waterAt(rx, ry))
                    continue;
                const level = levelAt(rx, ry);
                if (level < minLand)
                    minLand = level;
                if (level > maxLand)
                    maxLand = level;
            }
        }
        const flat = maxLand <= minLand;

        for (let ry = 0; ry < h; ry++) {
            for (let rx = 0; rx < w; rx++) {
                let color;
                if (waterAt(rx, ry)) {
                    color = WATER_RAMP[waterBand(rx, ry)];
                }
                else {
                    const t = flat ? 0.5 : (levelAt(rx, ry) - minLand) / (maxLand - minLand);
                    color = rampRgb(LAND_RAMP, t);
                    if (hasWaterNeighbor(rx, ry))
                        color = mixRgb(color, SHORE_SAND, 0.36);
                    if (slopeAt(rx, ry) !== 0)
                        color = mixRgb(color, RAMP_TINT, 0.28);
                }
                g.fillStyle = cssRgb(color);
                g.fillRect(rx * px, ry * px, px, px);
            }
        }

        g.lineWidth = 1;
        for (let ry = 0; ry < h; ry++) {
            for (let rx = 0; rx < w; rx++) {
                if (waterAt(rx, ry) || !inFocus(rx, ry))
                    continue;
                if (rx + 1 < w && !waterAt(rx + 1, ry) && inFocus(rx + 1, ry)) {
                    const major = (rx + 1) % 4 === 0;
                    g.strokeStyle = major ? "rgba(150,220,255,0.26)" : "rgba(120,190,255,0.07)";
                    g.beginPath();
                    g.moveTo((rx + 1) * px + 0.5, ry * px);
                    g.lineTo((rx + 1) * px + 0.5, (ry + 1) * px);
                    g.stroke();
                }
                if (ry + 1 < h && !waterAt(rx, ry + 1) && inFocus(rx, ry + 1)) {
                    const major = (ry + 1) % 4 === 0;
                    g.strokeStyle = major ? "rgba(150,220,255,0.26)" : "rgba(120,190,255,0.07)";
                    g.beginPath();
                    g.moveTo(rx * px, (ry + 1) * px + 0.5);
                    g.lineTo((rx + 1) * px, (ry + 1) * px + 0.5);
                    g.stroke();
                }
            }
        }

        g.strokeStyle = "rgba(150,225,205,0.22)";
        for (let ry = 0; ry < h; ry++) {
            for (let rx = 0; rx < w; rx++) {
                if (waterAt(rx, ry) || !inFocus(rx, ry))
                    continue;
                const level = levelAt(rx, ry);
                if (rx + 1 < w && !waterAt(rx + 1, ry) && inFocus(rx + 1, ry) && levelAt(rx + 1, ry) !== level) {
                    g.beginPath();
                    g.moveTo((rx + 1) * px + 0.5, ry * px);
                    g.lineTo((rx + 1) * px + 0.5, (ry + 1) * px);
                    g.stroke();
                }
                if (ry + 1 < h && !waterAt(rx, ry + 1) && inFocus(rx, ry + 1) && levelAt(rx, ry + 1) !== level) {
                    g.beginPath();
                    g.moveTo(rx * px, (ry + 1) * px + 0.5);
                    g.lineTo((rx + 1) * px, (ry + 1) * px + 0.5);
                    g.stroke();
                }
            }
        }

        g.strokeStyle = "rgba(135,225,255,0.7)";
        g.shadowColor = "rgba(80,200,255,0.85)";
        g.shadowBlur = px * 0.7;
        g.lineWidth = Math.max(1, px * 0.12);
        for (let ry = 0; ry < h; ry++) {
            for (let rx = 0; rx < w; rx++) {
                if (!waterAt(rx, ry))
                    continue;
                if (rx > 0 && !waterAt(rx - 1, ry)) {
                    g.beginPath();
                    g.moveTo(rx * px + 0.5, ry * px);
                    g.lineTo(rx * px + 0.5, (ry + 1) * px);
                    g.stroke();
                }
                if (rx + 1 < w && !waterAt(rx + 1, ry)) {
                    g.beginPath();
                    g.moveTo((rx + 1) * px + 0.5, ry * px);
                    g.lineTo((rx + 1) * px + 0.5, (ry + 1) * px);
                    g.stroke();
                }
                if (ry > 0 && !waterAt(rx, ry - 1)) {
                    g.beginPath();
                    g.moveTo(rx * px, ry * px + 0.5);
                    g.lineTo((rx + 1) * px, ry * px + 0.5);
                    g.stroke();
                }
                if (ry + 1 < h && !waterAt(rx, ry + 1)) {
                    g.beginPath();
                    g.moveTo(rx * px, (ry + 1) * px + 0.5);
                    g.lineTo((rx + 1) * px, (ry + 1) * px + 0.5);
                    g.stroke();
                }
            }
        }
        g.shadowBlur = 0;
        g.shadowColor = "transparent";

        g.strokeStyle = "rgba(170,235,255,0.09)";
        g.lineWidth = 1;
        for (let ry = 0; ry < h; ry++) {
            for (let rx = 0; rx < w; rx++) {
                if (!waterAt(rx, ry) || (rx * 31 + ry * 17) % 23 !== 0)
                    continue;
                const x = rx * px + px * 0.22;
                const y = ry * px + px * (0.35 + ((rx + ry) % 3) * 0.12);
                g.beginPath();
                g.moveTo(x, y);
                g.lineTo(x + px * 0.5, y);
                g.stroke();
            }
        }
        g.shadowColor = "rgba(160,225,255,1)";
        g.shadowBlur = px;
        g.strokeStyle = "rgba(190,235,255,0.55)";
        g.lineWidth = Math.max(1.5, px * 0.25);
        g.strokeRect(0, 0, sprite.width, sprite.height);
        g.shadowBlur = 0;
        g.shadowColor = "transparent";
        return new THREE.CanvasTexture(sprite);
    }

    function buildPlateGeometry(w, h) {
        const floor = { pos: [], uv: [] };
        const rock = { pos: [], uv: [] };
        const water = { pos: [], uv: [] };
        const deck = { pos: [], uv: [] };
        const push = (dst, x, y, z, u, v) => {
            dst.pos.push(x, y, z);
            dst.uv.push(u, v);
        };

        const quad = (dst, ax, ay, az, bx, by, bz, cx, cy, cz, dx, dy, dz, u0, v0, u1, v1) => {
            push(dst, ax, ay, az, u0, v1);
            push(dst, bx, by, bz, u0, v0);
            push(dst, cx, cy, cz, u1, v0);
            push(dst, ax, ay, az, u0, v1);
            push(dst, cx, cy, cz, u1, v0);
            push(dst, dx, dy, dz, u1, v1);
        };
        const isRamp = (rx, ry) => slopeAt(rx, ry) !== 0;
        const isDeck = (rx, ry) => deckAt(rx, ry) > 0;
        const isWater = (rx, ry) => landAt(rx, ry) === WATER_LAND_TYPE;

        const flatGround = (rx, ry) => isDeck(rx, ry) || !isRamp(rx, ry);

        minLevel = 255;
        for (let ry = 0; ry < h; ry++) {
            for (let rx = 0; rx < w; rx++) {
                const level = levelAt(rx, ry);
                if (level < minLevel)
                    minLevel = level;
            }
        }



        for (let ry = 0; ry < h; ry++) {
            for (let rx = 0; rx < w; rx++) {
                if (!flatGround(rx, ry))
                    continue;
                const level = levelAt(rx, ry);
                const wet = isWater(rx, ry);

                if (rx > 0 && flatGround(rx - 1, ry) &&
                    levelAt(rx - 1, ry) === level && isWater(rx - 1, ry) === wet)
                    continue;
                let end = rx + 1;
                while (end < w && flatGround(end, ry) &&
                    levelAt(end, ry) === level && isWater(end, ry) === wet)
                    end++;
                const y = level * LEVEL_STEP;
                quad(wet ? water : floor, rx, y, ry, rx, y, ry + 1, end, y, ry + 1, end, y, ry, rx / w, 1 - (ry + 1) / h, end / w, 1 - ry / h);
            }
        }



        for (let ry = 0; ry < h; ry++) {
            for (let rx = 0; rx < w; rx++) {
                if (!isRamp(rx, ry) || isDeck(rx, ry))
                    continue;
                const level = levelAt(rx, ry);
                const west = rx > 0 ? levelAt(rx - 1, ry) : level;
                const east = rx + 1 < w ? levelAt(rx + 1, ry) : level;
                const north = ry > 0 ? levelAt(rx, ry - 1) : level;
                const south = ry + 1 < h ? levelAt(rx, ry + 1) : level;
                const dropWest = Math.max(0, level - west);
                const dropEast = Math.max(0, level - east);
                const dropNorth = Math.max(0, level - north);
                const dropSouth = Math.max(0, level - south);


                const corner = (cx, cz) => (level - Math.max(cx === 0 ? dropWest : dropEast, cz === 0 ? dropNorth : dropSouth)) *
                    LEVEL_STEP;
                quad(isWater(rx, ry) ? water : floor, rx, corner(0, 0), ry, rx, corner(0, 1), ry + 1, rx + 1, corner(1, 1), ry + 1, rx + 1, corner(1, 0), ry, rx / w, 1 - (ry + 1) / h, (rx + 1) / w, 1 - ry / h);
            }
        }




        for (let ry = 0; ry < h; ry++) {
            for (let rx = 0; rx < w; rx++) {
                const level = levelAt(rx, ry);
                if (rx + 1 < w) {
                    const east = levelAt(rx + 1, ry);
                    const higherRamp = level > east ? isRamp(rx, ry) : isRamp(rx + 1, ry);
                    if (east !== level && !higherRamp) {
                        const low = Math.min(level, east) * LEVEL_STEP;
                        const high = Math.max(level, east) * LEVEL_STEP;
                        quad(rock, rx + 1, low, ry, rx + 1, low, ry + 1, rx + 1, high, ry + 1, rx + 1, high, ry, 0, 0, 0, 0);
                    }
                }
                if (ry + 1 < h) {
                    const south = levelAt(rx, ry + 1);
                    const higherRamp = level > south ? isRamp(rx, ry) : isRamp(rx, ry + 1);
                    if (south !== level && !higherRamp) {
                        const low = Math.min(level, south) * LEVEL_STEP;
                        const high = Math.max(level, south) * LEVEL_STEP;
                        quad(rock, rx, low, ry + 1, rx + 1, low, ry + 1, rx + 1, high, ry + 1, rx, high, ry + 1, 0, 0, 0, 0);
                    }
                }
            }
        }




        for (let ry = 0; ry < h; ry++) {
            for (let rx = 0; rx < w; rx++) {
                if (!isDeck(rx, ry))
                    continue;
                const top = (levelAt(rx, ry) + deckAt(rx, ry)) * LEVEL_STEP;
                const neighbourTop = (nx, ny) => isDeck(nx, ny)
                    ? (levelAt(nx, ny) + deckAt(nx, ny)) * LEVEL_STEP
                    : levelAt(nx, ny) * LEVEL_STEP;
                quad(deck, rx, top, ry, rx, top, ry + 1, rx + 1, top, ry + 1, rx + 1, top, ry, rx / w, 1 - (ry + 1) / h, (rx + 1) / w, 1 - ry / h);
                const sides = [];
                if (rx > 0)
                    sides.push({ nx: rx - 1, ny: ry, ax: rx, az: ry, bx: rx, bz: ry + 1 });
                if (rx + 1 < w)
                    sides.push({ nx: rx + 1, ny: ry, ax: rx + 1, az: ry, bx: rx + 1, bz: ry + 1 });
                if (ry > 0)
                    sides.push({ nx: rx, ny: ry - 1, ax: rx, az: ry, bx: rx + 1, bz: ry });
                if (ry + 1 < h)
                    sides.push({ nx: rx, ny: ry + 1, ax: rx, az: ry + 1, bx: rx + 1, bz: ry + 1 });
                for (const side of sides) {
                    const base = neighbourTop(side.nx, side.ny);
                    if (base >= top)
                        continue;
                    quad(deck, side.ax, base, side.az, side.bx, base, side.bz, side.bx, top, side.bz, side.ax, top, side.az, 0, 0, 0, 0);
                }
            }
        }
        const geometry = new THREE.BufferGeometry();
        const position = [...floor.pos, ...rock.pos, ...water.pos, ...deck.pos];
        const uv = [...floor.uv, ...rock.uv, ...water.uv, ...deck.uv];
        geometry.setAttribute("position", new THREE.Float32BufferAttribute(position, 3));
        geometry.setAttribute("uv", new THREE.Float32BufferAttribute(uv, 2));
        geometry.computeVertexNormals();


        let start = 0;
        const groups = [
            [floor.pos.length / 3, 0],
            [rock.pos.length / 3, 1],
            [water.pos.length / 3, 2],
            [deck.pos.length / 3, 3],
        ];
        for (const [count, material] of groups) {
            if (count > 0)
                geometry.addGroup(start, count, material);
            start += count;
        }
        return geometry;
    }
    function buildGround(w, h) {
        if (plate) {
            scene.remove(plate);
            plate.geometry.dispose();
        }
        const oldMaps = new Set();
        for (const material of plateMaterials) {
            if (material.map)
                oldMaps.add(material.map);
            material.dispose();
        }
        for (const map of oldMaps)
            map.dispose();
        const focus = terrainContentBounds(w, h);
        const texture = makeGridTexture(w, h, focus);
        texture.colorSpace = THREE.SRGBColorSpace;


        texture.anisotropy = renderer.capabilities.getMaxAnisotropy();



        const shaded = { flatShading: true, side: THREE.DoubleSide };
        const floorMaterial = new THREE.MeshLambertMaterial({ map: texture, flatShading: true });
        const rockMaterial = new THREE.MeshLambertMaterial({ color: CLIFF_TONE, ...shaded });
        const waterMaterial = new THREE.MeshLambertMaterial({ map: texture, color: 0xffffff, ...shaded });
        const deckMaterial = new THREE.MeshLambertMaterial({ color: DECK_TONE, ...shaded });
        plateMaterials = [floorMaterial, rockMaterial, waterMaterial, deckMaterial];


        plate = new THREE.Mesh(buildPlateGeometry(w, h), plateMaterials);
        scene.add(plate);
    }

    const entityMaterial = new THREE.MeshBasicMaterial({ vertexColors: true });
    const entities = new Map();
    const meshCategory = new Map();
    for (const category of CATEGORIES) {
        const mesh = new THREE.InstancedMesh(categoryGeometry(category), entityMaterial, MAX_SPOTS);
        mesh.count = 0;
        mesh.frustumCulled = false;
        scene.add(mesh);
        entities.set(category, mesh);
        meshCategory.set(mesh, category);
    }
    const dummy = new THREE.Object3D();
    const color = new THREE.Color();

    const entityLookup = {
        Infantry: [],
        Unit: [],
        Aircraft: [],
        Structure: [],
    };
    let lastHouses = [];

    const cursorMarker = new THREE.Mesh(new THREE.BoxGeometry(1.02, 0.12, 1.02), new THREE.MeshBasicMaterial({ color: 0xff7cc9, transparent: true, opacity: 0.95 }));
    cursorMarker.visible = false;
    scene.add(cursorMarker);


    const cursorHalo = new THREE.Mesh(new THREE.PlaneGeometry(3.4, 3.4), new THREE.MeshBasicMaterial({ color: 0xff7cc9, transparent: true, opacity: 0.22 }));
    cursorHalo.rotation.x = -Math.PI / 2;
    cursorHalo.visible = false;
    scene.add(cursorHalo);


    function makeGlowTexture() {
        const side = 128;
        const sprite = document.createElement("canvas");
        sprite.width = side;
        sprite.height = side;
        const g = sprite.getContext("2d");
        if (g) {
            const grad = g.createRadialGradient(side / 2, side / 2, 0, side / 2, side / 2, side / 2);
            grad.addColorStop(0, "rgba(255,255,255,1)");
            grad.addColorStop(0.35, "rgba(255,255,255,0.42)");
            grad.addColorStop(1, "rgba(255,255,255,0)");
            g.fillStyle = grad;
            g.fillRect(0, 0, side, side);
        }
        return new THREE.CanvasTexture(sprite);
    }
    const glowTexture = makeGlowTexture();
    function makeGlow(hex, opacity) {
        const mesh = new THREE.Mesh(new THREE.PlaneGeometry(1, 1), new THREE.MeshBasicMaterial({
            map: glowTexture,
            color: hex,
            transparent: true,
            opacity,
            blending: THREE.AdditiveBlending,
            depthWrite: false,
        }));
        mesh.rotation.x = -Math.PI / 2;
        mesh.visible = false;
        scene.add(mesh);
        return mesh;
    }
    const plateGlow = makeGlow(0x63b3ff, 0.32);
    const baseGlows = [makeGlow(0xffffff, 0.45), makeGlow(0xffffff, 0.45), makeGlow(0xffffff, 0.45), makeGlow(0xffffff, 0.45)];
    const scratchColor = new THREE.Color();

    function makeRingTexture() {
        const side = 256;
        const sprite = document.createElement("canvas");
        sprite.width = side;
        sprite.height = side;
        const g = sprite.getContext("2d");
        if (g) {
            const mid = side / 2;
            const grad = g.createRadialGradient(mid, mid, side * 0.24, mid, mid, mid);
            grad.addColorStop(0, "rgba(255,255,255,0)");
            grad.addColorStop(0.56, "rgba(255,255,255,0)");
            grad.addColorStop(0.70, "rgba(255,255,255,0.10)");
            grad.addColorStop(0.80, "rgba(255,255,255,0.85)");
            grad.addColorStop(0.84, "rgba(255,255,255,0.16)");
            grad.addColorStop(0.92, "rgba(255,255,255,0.04)");
            grad.addColorStop(1, "rgba(255,255,255,0)");
            g.fillStyle = grad;
            g.fillRect(0, 0, side, side);
        }
        return new THREE.CanvasTexture(sprite);
    }
    const ringTexture = makeRingTexture();
    ringTexture.colorSpace = THREE.SRGBColorSpace;
    function makeBaseRing() {
        const mesh = new THREE.Mesh(new THREE.PlaneGeometry(1, 1), new THREE.MeshBasicMaterial({
            map: ringTexture,
            color: 0xffffff,
            transparent: true,
            opacity: 0.75,
            blending: THREE.AdditiveBlending,
            depthWrite: false,
            side: THREE.DoubleSide,
        }));
        mesh.rotation.x = -Math.PI / 2;
        mesh.visible = false;
        scene.add(mesh);
        return mesh;
    }
    const baseRings = [makeBaseRing(), makeBaseRing(), makeBaseRing(), makeBaseRing()];

    const MAX_PATH_POINTS = 128;
    const pathLines = [];
    for (let i = 0; i < baseGlows.length; i++) {
        const positions = new THREE.BufferAttribute(new Float32Array(MAX_PATH_POINTS * 3), 3);
        const geometry = new THREE.BufferGeometry();
        geometry.setAttribute("position", positions);
        const material = new THREE.LineDashedMaterial({
            color: 0x41ecff,
            dashSize: 2.4,
            gapSize: 1.4,
            transparent: true,
            opacity: 1,
        });
        const line = new THREE.Line(geometry, material);
        line.visible = false;
        line.frustumCulled = false;
        scene.add(line);
        pathLines.push({ line, material, positions });
    }

    const highlight = new THREE.LineSegments(new THREE.EdgesGeometry(new THREE.BoxGeometry(1, 1, 1)), new THREE.LineBasicMaterial({ color: 0xaee8ff, transparent: true, opacity: 0.95 }));
    highlight.visible = false;
    highlight.frustumCulled = false;
    scene.add(highlight);


    const stage = (canvas.parentElement ?? document.body);
    const tip = document.createElement("div");
    tip.className = "map-tip";
    tip.style.display = "none";
    stage.append(tip);

    function applyCamera() {
        camera.position.set(orbitTarget.x + CAMERA_DISTANCE * Math.cos(orbit.azimuth) * Math.cos(orbit.elevation), orbitTarget.y + CAMERA_DISTANCE * Math.sin(orbit.elevation), orbitTarget.z + CAMERA_DISTANCE * Math.sin(orbit.azimuth) * Math.cos(orbit.elevation));
        camera.lookAt(orbitTarget);
        const spread = (view.w + view.h) * Math.SQRT1_2;
        const halfFromHeight = (spread * Math.sin(orbit.elevation)) / 2;
        const halfFromWidth = spread / 2 / Math.max(0.2, aspect);
        const halfHeight = (Math.max(halfFromHeight, halfFromWidth) * 2) / FIT / 2;
        camera.top = halfHeight * orbit.zoom;
        camera.bottom = -camera.top;
        camera.right = camera.top * aspect;
        camera.left = -camera.right;
        camera.updateProjectionMatrix();
    }

    function recenter() {
        orbitTarget.set(view.cx, 0, view.cz);
        applyCamera();
    }

    function fitBounds(bounds) {
        view.w = Math.min(extent.w, Math.max(1, bounds.maxX - bounds.minX + 1));
        view.h = Math.min(extent.h, Math.max(1, bounds.maxZ - bounds.minZ + 1));
        const cx = (bounds.minX + bounds.maxX) / 2;
        const cz = (bounds.minZ + bounds.maxZ) / 2;
        view.cx = Math.min(Math.max(cx, view.w / 2), extent.w - view.w / 2);
        view.cz = Math.min(Math.max(cz, view.h / 2), extent.h - view.h / 2);
        orbit.zoom = 1;
        recenter();
    }
    function frameWholeMap() {
        view.w = extent.w;
        view.h = extent.h;
        view.cx = extent.w / 2;
        view.cz = extent.h / 2;
        orbit.zoom = 1;
        recenter();
    }

    function actionBounds(snapshot) {
        const xs = [];
        const zs = [];
        for (const spot of snapshot.spots) {
            xs.push(spot.x);
            zs.push(spot.y);
        }
        for (const house of snapshot.houses) {
            if (!house.passive && !house.defeated && house.base_center) {
                xs.push(house.base_center[0]);
                zs.push(house.base_center[1]);
            }
        }
        if (xs.length === 0)
            return null;
        const pct = (values, p) => {
            const sorted = [...values].sort((a, b) => a - b);
            return sorted[Math.min(sorted.length - 1, Math.floor((sorted.length - 1) * p))];
        };


        const low = xs.length >= 12 ? 0.06 : 0;
        const high = xs.length >= 12 ? 0.94 : 1;
        return {
            minX: Math.max(0, pct(xs, low)),
            maxX: Math.min(extent.w, pct(xs, high)),
            minZ: Math.max(0, pct(zs, low)),
            maxZ: Math.min(extent.h, pct(zs, high)),
        };
    }

    function terrainContentBounds(w, h, pad = 12) {
        let minX = w;
        let minZ = h;
        let maxX = -1;
        let maxZ = -1;
        const take = (x, y) => {
            if (x < minX)
                minX = x;
            if (x > maxX)
                maxX = x;
            if (y < minZ)
                minZ = y;
            if (y > maxZ)
                maxZ = y;
        };
        for (let ry = 0; ry < h; ry++) {
            for (let rx = 0; rx < w; rx++) {
                const water = landAt(rx, ry) === WATER_LAND_TYPE;
                let shore = false;
                if (!water) {
                    for (const [dx, dy] of NEIGHBORS) {
                        const nx = rx + dx;
                        const ny = ry + dy;
                        if (nx >= 0 && ny >= 0 && nx < w && ny < h && landAt(nx, ny) === WATER_LAND_TYPE) {
                            shore = true;
                            break;
                        }
                    }
                }
                if (water || shore || levelAt(rx, ry) !== 0 || slopeAt(rx, ry) !== 0 || deckAt(rx, ry) > 0) {
                    take(rx, ry);
                }
            }
        }
        const action = latestSnapshot ? actionBounds(latestSnapshot) : null;
        if (action) {
            take(action.minX, action.minZ);
            take(action.maxX, action.maxZ);
        }
        if (maxX < 0)
            return null;
        return {
            minX: Math.max(0, minX - pad),
            minZ: Math.max(0, minZ - pad),
            maxX: Math.min(w - 1, maxX + pad),
            maxZ: Math.min(h - 1, maxZ + pad),
        };
    }

    function fitDefault(snapshot, force = false) {
        const action = actionBounds(snapshot);
        if (action) {
            const pad = 10;
            fitBounds({
                minX: Math.max(0, action.minX - pad),
                minZ: Math.max(0, action.minZ - pad),
                maxX: Math.min(extent.w - 1, action.maxX + pad),
                maxZ: Math.min(extent.h - 1, action.maxZ + pad),
            });
            framedToAction = true;
            return;
        }
        if (!framedToAction || force) {
            const content = terrainContentBounds(snapshot.map_width || 64, snapshot.map_height || 64, 4);
            if (content) {
                fitBounds(content);
            }
            else {
                frameWholeMap();
            }
        }
    }

    function markerScale(category) {
        const base = CATEGORY_SCALE[category] ?? 0.6;
        const worldPerPixel = (camera.top - camera.bottom) / Math.max(1, canvas.clientHeight);
        return Math.min(base * 8, Math.max(base, MIN_MARKER_PX * worldPerPixel));
    }

    function focusOn(gx, gz) {
        orbitTarget.set(gx, surfaceAt(gx, gz), gz);
        applyCamera();
    }
    function updateSpots(snapshot) {
        const spots = snapshot.spots;
        lastHouses = snapshot.houses;
        for (const category of CATEGORIES) {
            entities.get(category).count = 0;
            entityLookup[category].length = 0;
        }

        const houseColors = snapshot.houses.map((house, index) => houseColor(house, index));
        for (const spot of spots) {
            const mesh = entities.get(spot.category);
            if (!mesh || mesh.count >= MAX_SPOTS)
                continue;
            const index = mesh.count;
            mesh.count = index + 1;
            entityLookup[spot.category].push(spot);
            const scale = markerScale(spot.category);

            dummy.position.set(spot.x, spot.z * LEVEL_STEP + CATEGORY_HEIGHT[spot.category] * scale, spot.y);
            dummy.scale.set(scale, scale, scale);
            dummy.rotation.set(0, 0, 0);
            dummy.updateMatrix();
            mesh.setMatrixAt(index, dummy.matrix);
            const owner = spot.owner_index;
            const base = owner === 0xffff ? ORPHAN_COLOR : (houseColors[owner] ?? ORPHAN_COLOR);
            color.setStyle(spot.category === "Structure" ? wash(base, STRUCTURE_WASH) : base);
            mesh.setColorAt(index, color);
        }
        for (const category of CATEGORIES) {
            const mesh = entities.get(category);
            mesh.instanceMatrix.needsUpdate = true;
            if (mesh.instanceColor)
                mesh.instanceColor.needsUpdate = true;
        }
    }
    function updateCursor(debug) {
        const cell = debug?.cursor_cell;
        if (!cell) {
            cursorMarker.visible = false;
            cursorHalo.visible = false;
            return;
        }
        const ground = surfaceAt(cell[0], cell[1]);
        cursorMarker.visible = true;
        cursorHalo.visible = true;
        cursorMarker.position.set(cell[0] + 0.5, ground + 0.06, cell[1] + 0.5);
        cursorHalo.position.set(cell[0] + 0.5, ground + 0.02, cell[1] + 0.5);
    }
    function updateGlows(snapshot) {
        const reach = Math.max(view.w, view.h) * 2.0;
        plateGlow.visible = true;
        plateGlow.position.set(view.cx, minLevel * LEVEL_STEP - 0.15, view.cz);
        plateGlow.scale.set(reach, reach, 1);
        const bases = snapshot.houses.filter((house) => !house.passive && !house.defeated && house.base_center);
        const size = Math.min(48, Math.max(14, Math.max(view.w, view.h) * 0.18));
        const ringSize = Math.min(44, Math.max(16, Math.max(view.w, view.h) * 0.2));
        for (let i = 0; i < baseGlows.length; i++) {
            const glow = baseGlows[i];
            const ring = baseRings[i];
            const house = bases[i];
            if (!house?.base_center) {
                glow.visible = false;
                ring.visible = false;
                continue;
            }
            scratchColor.setStyle(houseColor(house, snapshot.houses.indexOf(house)));
            glow.material.color.copy(scratchColor);
            glow.visible = true;
            ring.material.color.copy(scratchColor);
            ring.visible = true;
            const [bx, bz] = house.base_center;
            const ground = surfaceAt(bx, bz);
            glow.position.set(bx, ground + 0.03, bz);
            glow.scale.set(size, size, 1);
            ring.position.set(bx, ground + 0.045, bz);
            ring.scale.set(ringSize, ringSize, 1);
        }
    }

    function updatePaths(debug) {
        const selected = debug?.selected ?? [];
        for (let i = 0; i < pathLines.length; i++) {
            const entry = pathLines[i];
            const steps = selected[i]?.path_preview ?? [];
            if (steps.length < 2) {
                entry.line.visible = false;
                continue;
            }
            const count = Math.min(steps.length, MAX_PATH_POINTS);
            const array = entry.positions.array;
            let blocked = false;
            for (let s = 0; s < count; s++) {
                const [cx, cy] = steps[s].cell;
                array[s * 3] = cx + 0.5;
                array[s * 3 + 1] = surfaceAt(cx, cy) + 0.7;
                array[s * 3 + 2] = cy + 0.5;
                blocked = blocked || !steps[s].walkable;
            }
            entry.positions.needsUpdate = true;
            entry.line.geometry.setDrawRange(0, count);
            entry.material.color.set(blocked ? 0xffca74 : 0x41ecff);


            entry.line.computeLineDistances();
            entry.line.visible = true;
        }
    }

    const projected = new THREE.Vector3();
    const calloutHost = calloutLayer ?? null;
    function chip(stem, title, sub, tint) {
        const wrap = document.createElement("div");
        wrap.className = "map-callout";
        wrap.style.setProperty("--stem", `${stem}px`);
        if (tint)
            wrap.style.setProperty("--tint", tint);
        const box = document.createElement("div");
        box.className = "map-callout-box";
        const head = document.createElement("b");
        head.textContent = title;
        box.append(head);
        if (sub) {
            const detail = document.createElement("em");
            detail.textContent = sub;
            box.append(detail);
        }
        const line = document.createElement("i");
        line.className = "map-callout-stem";
        const foot = document.createElement("s");
        foot.className = "map-callout-foot";
        wrap.append(box, line, foot);
        return wrap;
    }

    function place(el, gx, gy) {
        projected.set(gx, surfaceAt(gx, gy), gy).project(camera);
        if (projected.z > 1)
            return false;
        const left = (projected.x * 0.5 + 0.5) * canvas.clientWidth;
        const top = (-projected.y * 0.5 + 0.5) * canvas.clientHeight;
        if (left < 0 || top < 0 || left > canvas.clientWidth || top > canvas.clientHeight)
            return false;
        el.style.left = `${left.toFixed(1)}px`;
        el.style.top = `${top.toFixed(1)}px`;
        return true;
    }
    function updateCallouts(snapshot) {
        if (!calloutHost)
            return;
        calloutHost.textContent = "";
        const debug = snapshot.debug;
        const built = [];


        for (const unit of debug?.selected.slice(0, MAX_CALLOUTS) ?? []) {
            const state = unit.path_blocked
                ? t("map.pathBlocked")
                : unit.moving
                    ? `${t("map.moving")} · ${t("map.steps", { n: unit.path_steps_left })}`
                    : t("map.standby");
            built.push({
                el: chip(34 + built.length * 15, unit.type_name, `${state} · #${unit.stable_id}`, null),
                gx: unit.cell[0] + unit.sub[0],
                gy: unit.cell[1] + unit.sub[1],
            });
        }


        const room = MAX_CALLOUTS - built.length;
        if (room > 0) {
            const bases = snapshot.houses.filter((house) => !house.passive && !house.defeated && house.base_center);
            for (const house of bases.slice(0, room)) {
                const index = snapshot.houses.indexOf(house);
                built.push({
                    el: chip(34 + built.length * 15, house.name, t("map.base"), houseColor(house, index)),
                    gx: house.base_center[0],
                    gy: house.base_center[1],
                });
            }
        }
        for (const item of built) {
            calloutHost.append(item.el);
            if (!place(item.el, item.gx, item.gy))
                item.el.remove();
        }
        avoidCalloutOverlaps(built.map((item) => item.el).filter((el) => el.isConnected));
    }

    function avoidCalloutOverlaps(elements) {
        const placed = [];
        const gap = 7;
        for (const el of elements) {
            const box = el.querySelector(".map-callout-box");
            if (!box)
                continue;
            let stem = Number.parseFloat(el.style.getPropertyValue("--stem")) || 34;
            const anchorTop = Number.parseFloat(el.style.top) || 0;
            const limit = Math.max(stem, anchorTop - box.offsetHeight - 8);
            for (let pass = 0; pass < 4; pass++) {
                const rect = box.getBoundingClientRect();
                const hit = placed.find((other) => rect.right > other.left - gap &&
                    rect.left < other.right + gap &&
                    rect.bottom > other.top - gap &&
                    rect.top < other.bottom + gap);
                if (!hit)
                    break;
                const lift = hit.bottom + gap - rect.top;
                if (lift <= 0)
                    break;
                stem = Math.min(limit, stem + lift);
                el.style.setProperty("--stem", `${stem.toFixed(1)}px`);
                if (stem >= limit)
                    break;
            }
            placed.push(box.getBoundingClientRect());
        }
    }

    const raycaster = new THREE.Raycaster();
    const ndc = new THREE.Vector2();
    const hoverMatrix = new THREE.Matrix4();
    const hoverPos = new THREE.Vector3();
    const hoverQuat = new THREE.Quaternion();
    const hoverScale = new THREE.Vector3();
    let pointerX = 0;
    let pointerY = 0;
    let pointerInside = false;

    function ownerName(spot) {
        if (spot.owner_index === 0xffff)
            return t("map.orphan");
        return lastHouses[spot.owner_index]?.name ?? t("map.orphan");
    }

    function updateHover() {
        if (!pointerInside || drag.mode) {
            highlight.visible = false;
            tip.style.display = "none";
            return;
        }
        const rect = canvas.getBoundingClientRect();
        ndc.set(((pointerX - rect.left) / rect.width) * 2 - 1, -(((pointerY - rect.top) / rect.height) * 2 - 1));
        raycaster.setFromCamera(ndc, camera);
        const hits = raycaster.intersectObjects([...entities.values()], false);
        const hit = hits[0];
        const id = hit?.instanceId;
        const mesh = hit?.object;
        const category = mesh ? meshCategory.get(mesh) : undefined;
        if (!mesh || category === undefined || id === undefined) {
            highlight.visible = false;
            tip.style.display = "none";
            return;
        }
        mesh.getMatrixAt(id, hoverMatrix);
        hoverMatrix.decompose(hoverPos, hoverQuat, hoverScale);
        const scale = markerScale(category) * 1.5;
        highlight.position.copy(hoverPos);
        highlight.scale.set(scale, scale, scale);
        highlight.visible = true;
        const spot = entityLookup[category][id];
        tip.textContent = spot ? `${spot.category} · ${ownerName(spot)}` : "";
        tip.style.display = spot ? "block" : "none";
        const stageRect = stage.getBoundingClientRect();
        tip.style.left = `${pointerX - stageRect.left + 14}px`;
        tip.style.top = `${pointerY - stageRect.top + 14}px`;
    }

    function pick(gx, gy) {
        const rect = canvas.getBoundingClientRect();
        ndc.set(((gx - rect.left) / rect.width) * 2 - 1, -(((gy - rect.top) / rect.height) * 2 - 1));
        raycaster.setFromCamera(ndc, camera);
        const hits = raycaster.intersectObjects([...entities.values()], false);
        if (hits.length > 0) {
            const hit = hits[0];
            const category = meshCategory.get(hit.object);
            const spot = category !== undefined && hit.instanceId !== undefined
                ? entityLookup[category][hit.instanceId]
                : undefined;
            if (spot)
                return { gx: spot.x, gz: spot.y };
        }


        if (plate) {
            const ground = raycaster.intersectObject(plate, false);
            const point = ground[0]?.point;
            if (point)
                return { gx: point.x, gz: point.z };
        }
        return null;
    }
    const drag = {
        mode: null,
        x: 0,
        y: 0,
        moved: false,
    };
    function bindInteractions() {
        canvas.addEventListener("pointerdown", (event) => {
            drag.mode = event.button === 2 || event.shiftKey ? "pan" : "rotate";
            drag.x = event.clientX;
            drag.y = event.clientY;
            drag.moved = false;
            canvas.setPointerCapture(event.pointerId);
        });
        canvas.addEventListener("pointerup", (event) => {
            const wasClick = drag.mode === "rotate" && !drag.moved;
            drag.mode = null;
            canvas.releasePointerCapture(event.pointerId);

            if (wasClick) {
                const target = pick(event.clientX, event.clientY);
                if (target)
                    focusOn(target.gx, target.gz);
            }
        });
        canvas.addEventListener("pointermove", (event) => {
            pointerX = event.clientX;
            pointerY = event.clientY;
            pointerInside = true;
            if (!drag.mode)
                return;
            const dx = event.clientX - drag.x;
            const dy = event.clientY - drag.y;
            if (Math.abs(dx) + Math.abs(dy) > 2)
                drag.moved = true;
            if (drag.mode === "rotate") {
                orbit.azimuth -= dx * 0.008;
                orbit.elevation = Math.min(1.45, Math.max(0.12, orbit.elevation + dy * 0.006));
            }
            else {


                const worldPerPixel = (camera.top - camera.bottom) / canvas.clientHeight;
                const right = new THREE.Vector3().setFromMatrixColumn(camera.matrix, 0);
                const up = new THREE.Vector3().setFromMatrixColumn(camera.matrix, 1);
                orbitTarget.addScaledVector(right, -dx * worldPerPixel);
                orbitTarget.addScaledVector(up, dy * worldPerPixel);
            }
            drag.x = event.clientX;
            drag.y = event.clientY;
            applyCamera();
        });
        canvas.addEventListener("pointerleave", () => {
            pointerInside = false;
        });
        canvas.addEventListener("contextmenu", (event) => event.preventDefault());
        canvas.addEventListener("wheel", (event) => {
            event.preventDefault();
            zoom(1 / (1 + Math.sign(event.deltaY) * 0.12));
        }, { passive: false });
    }
    function zoom(factor) {
        orbit.zoom = Math.min(3, Math.max(0.35, orbit.zoom / factor));
        applyCamera();
    }
    function resize() {
        const width = canvas.clientWidth;
        const height = canvas.clientHeight;
        if (width === 0 || height === 0)
            return;
        renderer.setSize(width, height, false);
        aspect = width / height;

        applyCamera();
    }
    function render() {
        requestAnimationFrame(render);
        updateHover();


        const now = performance.now();
        for (let i = 0; i < baseRings.length; i++) {
            const ring = baseRings[i];
            if (!ring.visible)
                continue;
            ring.material.opacity = 0.58 + 0.22 * (0.5 + 0.5 * Math.sin(now * 0.0016 + i * 1.9));
        }
        renderer.render(scene, camera);
    }
    buildGround(extent.w, extent.h);
    recenter();
    bindInteractions();
    new ResizeObserver(resize).observe(canvas.parentElement);
    resize();
    render();
    return {
        draw(snapshot) {
            const w = snapshot.map_width || 64;
            const h = snapshot.map_height || 64;


            if (snapshot.terrain) {
                const grid = snapshot.terrain;
                const count = grid.width * grid.height;
                terrain = {
                    width: grid.width,
                    height: grid.height,
                    levels: decodeHex(grid.levels, count),
                    land: decodeHex(grid.land_types, count),
                    slope: decodeHex(grid.slope_types, count),
                    deck: decodeHex(grid.deck_rises, count),
                };
            }
            latestSnapshot = snapshot;
            if (w !== extent.w || h !== extent.h) {
                extent = { w, h };
                buildGround(w, h);
                framedToAction = false;
                fitDefault(snapshot);
            }
            else if (terrain && snapshot.terrain) {
                buildGround(w, h);
                framedToAction = false;
                fitDefault(snapshot);
            }
            if (!framedToAction)
                fitDefault(snapshot);
            updateSpots(snapshot);
            updateCursor(snapshot.debug);
            updateGlows(snapshot);
            updatePaths(snapshot.debug);


            updateCallouts(snapshot);
        },
        zoomBy(factor) {
            zoom(factor);
        },
        resetView() {
            orbit.azimuth = ISO_AZIMUTH;
            orbit.elevation = ISO_ELEVATION;
            orbit.zoom = 1;
            framedToAction = false;
            if (latestSnapshot) {
                fitDefault(latestSnapshot, true);
            }
            else {
                frameWholeMap();
            }
        },
        dispose() {
            glowTexture.dispose();
            for (const entry of pathLines) {
                entry.line.geometry.dispose();
                entry.material.dispose();
            }
            for (const glow of [plateGlow, ...baseGlows]) {
                glow.geometry.dispose();
                glow.material.dispose();
            }
            ringTexture.dispose();
            for (const ring of baseRings) {
                ring.geometry.dispose();
                ring.material.dispose();
            }
            if (plate)
                plate.geometry.dispose();
            const maps = new Set();
            for (const material of plateMaterials) {
                if (material.map)
                    maps.add(material.map);
                material.dispose();
            }
            for (const map of maps)
                map.dispose();
            for (const category of CATEGORIES) {
                entities.get(category).geometry.dispose();
            }
            entityMaterial.dispose();
            highlight.geometry.dispose();
            highlight.material.dispose();
            cursorMarker.geometry.dispose();
            cursorMarker.material.dispose();
            cursorHalo.geometry.dispose();
            cursorHalo.material.dispose();
            tip.remove();
            renderer.dispose();
        },
    };
}
