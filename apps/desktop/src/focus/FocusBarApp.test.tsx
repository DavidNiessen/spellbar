import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it } from "vitest";
import { createMockFocusBackend, mockFocusState } from "../ipc/mockFocus";
import { BAR_HEIGHT, clock, EXPANDED_HEIGHT, FocusBarApp, nudgeText } from "./FocusBarApp";

afterEach(cleanup);

const START = 1_800_000_000_000;

function setup(minutes = 25) {
  let time = START;
  const now = () => time;
  const backend = createMockFocusBackend({ now, state: mockFocusState(START, minutes) });
  const user = userEvent.setup();
  render(<FocusBarApp backend={backend} now={now} />);
  return {
    backend,
    user,
    advance(ms: number) {
      time += ms;
    },
  };
}

const timer = () => screen.getByRole("timer");

describe("focus bar", () => {
  it("formats the time left", () => {
    expect(clock(0)).toBe("0:00");
    expect(clock(59_001)).toBe("1:00");
    expect(clock(25 * 60_000)).toBe("25:00");
    expect(clock(2 * 3_600_000 + 61_000)).toBe("2:01:01");
  });

  it("shows the goal, the preset and the time left", async () => {
    setup();
    await waitFor(() => expect(timer().textContent).toBe("25:00"));
    expect(screen.getByText("Write the report")).toBeTruthy();
    expect(screen.getByText("Deep Work")).toBeTruthy();
  });

  it("pauses, resumes and adds five minutes", async () => {
    const { backend, user } = setup();
    await waitFor(() => expect(timer().textContent).toBe("25:00"));
    await user.click(screen.getByRole("button", { name: "Pause" }));
    await waitFor(() => expect(screen.getByText("Paused")).toBeTruthy());
    expect(timer().getAttribute("aria-label")).toBe("25:00 left, paused");
    await user.click(screen.getByRole("button", { name: "Resume" }));
    await user.click(screen.getByRole("button", { name: "Add 5 Minutes" }));
    await waitFor(() => expect(timer().textContent).toBe("30:00"));
    expect(backend.calls).toEqual(["pause", "pause", "extend:5"]);
  });

  it("asks before ending the session", async () => {
    const { backend, user } = setup();
    await waitFor(() => expect(timer().textContent).toBe("25:00"));
    await user.click(screen.getByRole("button", { name: "End Session" }));
    expect(screen.getByText(/End this session with 25:00 to go/)).toBeTruthy();
    await waitFor(() => expect(backend.heights.at(-1)).toBe(EXPANDED_HEIGHT));
    await user.click(screen.getByRole("button", { name: "Keep Going" }));
    await waitFor(() => expect(backend.heights.at(-1)).toBe(BAR_HEIGHT));
    expect(backend.calls).toEqual([]);

    await user.click(screen.getByRole("button", { name: "End Session" }));
    const end = screen.getAllByRole("button", { name: "End Session" }).at(-1);
    if (!end) throw new Error("no end button");
    await user.click(end);
    expect(backend.calls).toEqual(["end"]);
    await waitFor(() => expect(screen.queryByRole("timer")).toBeNull());
  });

  it("explains a blocked app and offers to quit or allow it", async () => {
    const { backend, user } = setup();
    await waitFor(() => expect(timer().textContent).toBe("25:00"));
    act(() =>
      backend.nudge({
        name: "Slack",
        site: false,
        app: "slack",
        window: "42",
        done: "minimized",
        goal: "Write the report",
      }),
    );
    expect(screen.getByRole("status").textContent).toBe(
      "Slack was minimized. Back to Write the report.",
    );
    expect(screen.getByText(/1 distraction/)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Quit Slack" }));
    expect(backend.calls).toEqual(["quit:42"]);
    await waitFor(() => expect(screen.queryByRole("status")).toBeNull());

    act(() =>
      backend.nudge({
        name: "Slack",
        site: false,
        app: "slack",
        window: "42",
        done: "minimized",
        goal: "Write the report",
      }),
    );
    await user.click(screen.getByRole("button", { name: "Allow This Session" }));
    expect(backend.calls).toEqual(["quit:42", "allow:slack"]);
  });

  it("words notes about sites and apps", () => {
    const base = { app: null, window: null, goal: "Write" };
    expect(nudgeText({ ...base, name: "youtube.com", site: true, done: "none" })).toBe(
      "youtube.com is on your block list.",
    );
    expect(nudgeText({ ...base, name: "Steam", site: false, done: "quit" })).toBe(
      "Steam was asked to quit.",
    );
  });

  it("counts down between updates", async () => {
    const { advance } = setup();
    await waitFor(() => expect(timer().textContent).toBe("25:00"));
    advance(61_000);
    await waitFor(() => expect(timer().textContent).toBe("23:59"), { timeout: 2000 });
  });
});
