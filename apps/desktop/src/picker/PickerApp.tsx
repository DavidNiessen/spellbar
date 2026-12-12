import { useCallback, useEffect, useRef, useState } from "react";
import type { Backend } from "../ipc/backend";
import type { PickerFrame } from "../ipc/types";
import styles from "./PickerApp.module.css";

/** Pixels across the magnifier; odd, so one sits in the middle. */
export const LOUPE_PIXELS = 11;
/** Size of one magnified pixel in CSS pixels. */
const LOUPE_SCALE = 12;
/** Distance of the magnifier from the pointer, in CSS pixels. */
const LOUPE_OFFSET = 24;

interface Point {
  x: number;
  y: number;
}

/** `#rrggbb` of the pixel at `point`, or `null` outside the capture. */
export function pixelHex(
  pixels: Uint8ClampedArray,
  frame: PickerFrame,
  point: Point,
): string | null {
  if (point.x < 0 || point.y < 0 || point.x >= frame.width || point.y >= frame.height) return null;
  const at = (point.y * frame.width + point.x) * 4;
  if (at + 2 >= pixels.length) return null;
  const hex = (value: number) => value.toString(16).padStart(2, "0");
  return `#${hex(pixels[at] ?? 0)}${hex(pixels[at + 1] ?? 0)}${hex(pixels[at + 2] ?? 0)}`;
}

/** The capture pixel under a point of the window, which shows the capture stretched over it. */
export function captureAt(frame: PickerFrame, clientX: number, clientY: number): Point {
  const width = window.innerWidth || frame.width;
  const height = window.innerHeight || frame.height;
  return {
    x: Math.min(frame.width - 1, Math.max(0, Math.floor((clientX * frame.width) / width))),
    y: Math.min(frame.height - 1, Math.max(0, Math.floor((clientY * frame.height) / height))),
  };
}

/**
 * The color picker window: a capture of the screen with a magnifier under the pointer.
 * Click or ↵ picks the pixel in the middle of the magnifier, the arrow keys move it by one
 * pixel (ten with Shift), Escape cancels. The main process reads the color from its own copy
 * of the capture.
 */
export function PickerApp({ backend }: { backend: Backend }) {
  const [frame, setFrame] = useState<PickerFrame | null>(null);
  const [pixels, setPixels] = useState<Uint8ClampedArray | null>(null);
  const [point, setPoint] = useState<Point | null>(null);
  const [failed, setFailed] = useState(false);
  const screen = useRef<HTMLCanvasElement>(null);
  const loupe = useRef<HTMLCanvasElement>(null);

  useEffect(
    () =>
      backend.onPickerStarted((started) => {
        setFrame(started);
        setPixels(null);
        setPoint(null);
        setFailed(false);
        backend.pickerPixels(started).then(setPixels, (error: unknown) => {
          console.warn("could not load the screen capture", error);
          setFailed(true);
        });
      }),
    [backend],
  );

  // Draws the capture once its pixels arrived.
  useEffect(() => {
    const canvas = screen.current;
    if (!frame || !pixels || !canvas) return;
    canvas.width = frame.width;
    canvas.height = frame.height;
    const context = canvas.getContext("2d");
    if (!context || pixels.length < frame.width * frame.height * 4) return;
    const image = new ImageData(new Uint8ClampedArray(pixels), frame.width, frame.height);
    context.putImageData(image, 0, 0);
  }, [frame, pixels]);

  // Draws the magnified pixels around the pointer.
  useEffect(() => {
    const source = screen.current;
    const target = loupe.current;
    if (!source || !target || !point || !pixels) return;
    const context = target.getContext("2d");
    if (!context) return;
    const half = Math.floor(LOUPE_PIXELS / 2);
    context.imageSmoothingEnabled = false;
    context.fillStyle = "#000";
    context.fillRect(0, 0, target.width, target.height);
    context.drawImage(
      source,
      point.x - half,
      point.y - half,
      LOUPE_PIXELS,
      LOUPE_PIXELS,
      0,
      0,
      target.width,
      target.height,
    );
  }, [point, pixels]);

  const finish = useCallback(
    (picked: Point | null) => {
      if (!frame) return;
      backend.pickerDone(frame.generation, picked);
      setFrame(null);
      setPixels(null);
      setPoint(null);
    },
    [backend, frame],
  );

  useEffect(() => {
    if (!frame) return;
    const onKey = (event: KeyboardEvent) => {
      const step = event.shiftKey ? 10 : 1;
      const move = (dx: number, dy: number) => {
        event.preventDefault();
        setPoint((current) => {
          const from = current ?? {
            x: Math.floor(frame.width / 2),
            y: Math.floor(frame.height / 2),
          };
          return {
            x: Math.min(frame.width - 1, Math.max(0, from.x + dx)),
            y: Math.min(frame.height - 1, Math.max(0, from.y + dy)),
          };
        });
      };
      switch (event.key) {
        case "Escape":
          event.preventDefault();
          finish(null);
          break;
        case "Enter":
          event.preventDefault();
          if (point) finish(point);
          break;
        case "ArrowLeft":
          move(-step, 0);
          break;
        case "ArrowRight":
          move(step, 0);
          break;
        case "ArrowUp":
          move(0, -step);
          break;
        case "ArrowDown":
          move(0, step);
          break;
      }
    };
    const onMove = (event: PointerEvent) =>
      setPoint(captureAt(frame, event.clientX, event.clientY));
    const onClick = (event: MouseEvent) => finish(captureAt(frame, event.clientX, event.clientY));
    const onMenu = (event: MouseEvent) => {
      event.preventDefault();
      finish(null);
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("pointermove", onMove);
    window.addEventListener("click", onClick);
    window.addEventListener("contextmenu", onMenu);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("click", onClick);
      window.removeEventListener("contextmenu", onMenu);
    };
  }, [frame, point, finish]);

  if (!frame) return <div className={styles.idle} />;

  const hex = pixels && point ? pixelHex(pixels, frame, point) : null;
  const size = LOUPE_PIXELS * LOUPE_SCALE;
  // Where the magnifier goes: beside the pointer, flipped near the right and bottom edges.
  let left = 0;
  let top = 0;
  if (point) {
    const cssX = (point.x + 0.5) * (window.innerWidth / frame.width);
    const cssY = (point.y + 0.5) * (window.innerHeight / frame.height);
    left =
      cssX + LOUPE_OFFSET + size > window.innerWidth
        ? cssX - LOUPE_OFFSET - size
        : cssX + LOUPE_OFFSET;
    top =
      cssY + LOUPE_OFFSET + size + 32 > window.innerHeight
        ? cssY - LOUPE_OFFSET - size - 32
        : cssY + LOUPE_OFFSET;
  }

  return (
    <div className={styles.window} data-testid="picker">
      <canvas ref={screen} className={styles.screen} />
      {failed ? (
        <div className={styles.message} role="alert">
          The screen could not be captured. Press Escape.
        </div>
      ) : null}
      {point && pixels ? (
        <div className={styles.loupe} style={{ left, top }}>
          <div className={styles.lens} style={{ width: size, height: size }}>
            <canvas ref={loupe} width={size} height={size} />
            <div
              className={styles.center}
              style={{
                left: Math.floor(LOUPE_PIXELS / 2) * LOUPE_SCALE,
                top: Math.floor(LOUPE_PIXELS / 2) * LOUPE_SCALE,
                width: LOUPE_SCALE,
                height: LOUPE_SCALE,
              }}
            />
          </div>
          <div className={styles.label} role="status">
            <span className={styles.swatch} style={{ background: hex ?? "transparent" }} />
            {hex}
          </div>
        </div>
      ) : null}
      <div className={styles.hint}>Click to pick · ←↑↓→ to move · Esc to cancel</div>
    </div>
  );
}
