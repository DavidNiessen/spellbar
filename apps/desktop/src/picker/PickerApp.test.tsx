import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { createMockBackend } from "../ipc/mock";
import { captureAt, PickerApp, pixelHex } from "./PickerApp";

/** Lets the mock's microtasks and promises settle. */
async function settle() {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
}

describe("PickerApp", () => {
  beforeEach(() => {
    // jsdom draws nothing; the colors come from the pixels, not the canvas.
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  });

  it("shows the color under the pointer and picks it on click", async () => {
    const backend = createMockBackend();
    render(<PickerApp backend={backend} />);
    expect(screen.queryByTestId("picker")).toBeNull();

    // The window is as large as the capture, so window and capture pixels are the same.
    act(() => backend.startPicker(window.innerWidth, window.innerHeight));
    await settle();
    const picker = screen.getByTestId("picker");

    fireEvent.pointerMove(picker, { clientX: 16, clientY: 32 });
    expect(screen.getByRole("status").textContent).toBe("#102080");

    fireEvent.click(picker, { clientX: 255, clientY: 1 });
    expect(backend.pickerAnswers()).toEqual([{ generation: 1, point: { x: 255, y: 1 } }]);
    expect(screen.queryByTestId("picker")).toBeNull();
  });

  it("moves with the arrow keys, picks with Enter and cancels with Escape", async () => {
    const backend = createMockBackend();
    render(<PickerApp backend={backend} />);
    act(() => backend.startPicker(window.innerWidth, window.innerHeight));
    await settle();

    fireEvent.pointerMove(screen.getByTestId("picker"), { clientX: 10, clientY: 10 });
    fireEvent.keyDown(window, { key: "ArrowRight" });
    fireEvent.keyDown(window, { key: "ArrowDown", shiftKey: true });
    expect(screen.getByRole("status").textContent).toBe("#0b1480");
    fireEvent.keyDown(window, { key: "Enter" });
    expect(backend.pickerAnswers()[0]?.point).toEqual({ x: 11, y: 20 });

    act(() => backend.startPicker(window.innerWidth, window.innerHeight));
    await settle();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(backend.pickerAnswers()[1]).toEqual({ generation: 2, point: null });
  });

  it("maps window points onto captures of other sizes", () => {
    const frame = { generation: 1, width: window.innerWidth * 2, height: window.innerHeight * 2 };
    expect(captureAt(frame, 10.5, 3)).toEqual({ x: 21, y: 6 });
    expect(captureAt(frame, -5, 1e6)).toEqual({ x: 0, y: frame.height - 1 });
    const pixels = new Uint8ClampedArray([255, 136, 0, 255]);
    const tiny = { generation: 1, width: 1, height: 1 };
    expect(pixelHex(pixels, tiny, { x: 0, y: 0 })).toBe("#ff8800");
    expect(pixelHex(pixels, tiny, { x: 1, y: 0 })).toBeNull();
  });
});
