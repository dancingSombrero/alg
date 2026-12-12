// The map: the track coloured by time over OpenStreetMap tiles (or a plain
// background with a graticule), legs labelled, the shared time ticks marked.
// Static (no interaction): it is a page to print.

import { useEffect, useRef } from "react";
import L from "leaflet";
import "leaflet/dist/leaflet.css";
import type { Tiles, WindowReport } from "./model";
import { breaks, positionAt, runs } from "./segments";
import { timeColour } from "./timeColour";
import { waitFor } from "./ready";

export const OSM_TILES = "https://tile.openstreetmap.org/{z}/{x}/{y}.png";
/** A transparent pixel, for a tile missing from an embedded set. */
const NO_TILE = "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";

/** Tiles embedded in a saved page (`injectTiles`), or null to fetch them. */
function embeddedTiles(): Record<string, string> | null {
  const el = document.getElementById("alg-tiles");
  if (!el?.textContent) return null;
  try {
    return JSON.parse(el.textContent) as Record<string, string>;
  } catch {
    return null;
  }
}

/** OSM tiles, from the page's embedded set when it has one. */
function osmLayer(options: L.TileLayerOptions): L.TileLayer {
  const embedded = embeddedTiles();
  if (!embedded) return L.tileLayer(OSM_TILES, options);
  const Embedded = L.TileLayer.extend({
    getTileUrl(c: L.Coords) {
      const png = embedded[`${c.z}/${c.x}/${c.y}`];
      return png ? `data:image/png;base64,${png}` : NO_TILE;
    },
  }) as unknown as new (url: string, o: L.TileLayerOptions) => L.TileLayer;
  return new Embedded(OSM_TILES, options);
}
/** Give up waiting for tiles after this long (the page is still printed). */
const TILE_TIMEOUT_MS = 20_000;
/** Tick labels closer than this (px) to an earlier one are left out. */
const TICK_SPACING_PX = 34;

function graticuleStep(span: number): number {
  for (const s of [0.05, 0.1, 0.25, 0.5, 1, 2, 5, 10, 20]) if (span / s <= 8) return s;
  return 30;
}

function drawGraticule(map: L.Map, layer: L.LayerGroup) {
  const b = map.getBounds();
  const step = graticuleStep(Math.max(b.getEast() - b.getWest(), b.getNorth() - b.getSouth()));
  const style = { color: "#c9ced4", weight: 0.75, interactive: false };
  for (let x = Math.ceil(b.getWest() / step) * step; x <= b.getEast(); x += step) {
    L.polyline(
      [
        [b.getSouth(), x],
        [b.getNorth(), x],
      ],
      style,
    ).addTo(layer);
  }
  for (let y = Math.ceil(b.getSouth() / step) * step; y <= b.getNorth(); y += step) {
    L.polyline(
      [
        [y, b.getWest()],
        [y, b.getEast()],
      ],
      style,
    ).addTo(layer);
  }
}

function label(text: string, cls: string): L.DivIcon {
  const el = document.createElement("span");
  el.textContent = text;
  return L.divIcon({ className: `map-label ${cls}`, html: el, iconSize: undefined });
}

export default function MapView({ w, tiles }: { w: WindowReport; tiles: Tiles }) {
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const el = ref.current;
    if (!el || !w.bbox) return;
    const done = waitFor(`map-${w.number}`);
    const map = L.map(el, {
      renderer: L.svg({ padding: 0.2 }),
      zoomControl: false,
      attributionControl: true,
      dragging: false,
      scrollWheelZoom: false,
      doubleClickZoom: false,
      boxZoom: false,
      keyboard: false,
      touchZoom: false,
      zoomSnap: 0.25,
      fadeAnimation: false,
      zoomAnimation: false,
      markerZoomAnimation: false,
    });
    map.attributionControl.setPrefix(false);
    const [x0, y0, x1, y1] = w.bbox;
    map.fitBounds(
      [
        [y0, x0],
        [y1, x1],
      ],
      { padding: [28, 28], maxZoom: 15, animate: false },
    );

    const s = w.series;
    const colour = timeColour(w.plot.start_ms, w.plot.end_ms);
    const ll = (i: number): L.LatLngTuple => [s.lat[i]!, s.lon[i]!];

    // White casing under each run, then the run in time-coloured pieces.
    const runList = runs(s);
    for (const [a, b] of runList) {
      const pts = [];
      for (let i = a; i <= b; i++) pts.push(ll(i));
      L.polyline(pts, { color: "#ffffff", weight: 5, opacity: 0.9, interactive: false }).addTo(map);
    }
    for (const [a, b] of breaks(s)) {
      L.polyline([ll(a), ll(b)], {
        color: "#7a7f86",
        weight: 1.5,
        dashArray: "3 4",
        interactive: false,
      }).addTo(map);
    }
    // Pieces of ~8 points share a colour: smooth enough, and far fewer paths.
    for (const [a, b] of runList) {
      for (let i = a; i < b; i += 8) {
        const j = Math.min(b, i + 8);
        const pts = [];
        for (let k = i; k <= j; k++) pts.push(ll(k));
        L.polyline(pts, {
          color: colour((s.t[i]! + s.t[j]!) / 2),
          weight: 2.5,
          lineCap: "round",
          interactive: false,
        }).addTo(map);
      }
      if (a === b) {
        L.circleMarker(ll(a), {
          radius: 2,
          color: colour(s.t[a]!),
          weight: 2,
          interactive: false,
        }).addTo(map);
      }
    }

    // Time ticks: a dot on the track, labelled where there is room.
    const placed: L.Point[] = [];
    for (const t of w.ticks) {
      const pos = positionAt(s, t.ms);
      if (!pos) continue;
      L.circleMarker(pos, {
        radius: 3,
        color: "#ffffff",
        weight: 1.5,
        fillColor: colour(t.ms),
        fillOpacity: 1,
        interactive: false,
      }).addTo(map);
      const p = map.latLngToContainerPoint(pos);
      if (placed.some((q) => q.distanceTo(p) < TICK_SPACING_PX)) continue;
      placed.push(p);
      L.marker(pos, {
        icon: label(t.label, "map-tick"),
        interactive: false,
        keyboard: false,
      }).addTo(map);
    }

    // Legs: labelled at their first point, with an end dot.
    for (const leg of w.legs) {
      L.circleMarker(ll(leg.last), {
        radius: 3.5,
        color: "#191919",
        weight: 1.5,
        fillColor: "#ffffff",
        fillOpacity: 1,
        interactive: false,
      }).addTo(map);
      L.marker(ll(leg.first), {
        icon: label(leg.label, "map-leg"),
        interactive: false,
        keyboard: false,
      }).addTo(map);
    }

    let timer: ReturnType<typeof setTimeout> | undefined;
    if (tiles === "osm") {
      const layer = osmLayer({
        attribution:
          '© <a href="https://www.openstreetmap.org/copyright">OpenStreetMap</a> contributors',
        maxZoom: 19,
      });
      layer.once("load", () => {
        el.dataset.tiles = "loaded";
        done();
      });
      layer.addTo(map);
      timer = setTimeout(() => {
        el.dataset.tiles = "incomplete";
        done();
      }, TILE_TIMEOUT_MS);
    } else {
      const g = L.layerGroup().addTo(map);
      drawGraticule(map, g);
      g.eachLayer((l) => (l as L.Polyline).bringToBack());
      map.attributionControl.addAttribution("No base map");
      el.dataset.tiles = "none";
      done();
    }
    return () => {
      clearTimeout(timer);
      map.remove();
      done();
    };
  }, [w, tiles]);

  if (!w.bbox) return <div className="map map-empty">No positions for this flight.</div>;
  return (
    <div
      className="map"
      ref={ref}
      role="img"
      aria-label={`Map of the track, ${w.legs.length} leg(s)`}
    />
  );
}
