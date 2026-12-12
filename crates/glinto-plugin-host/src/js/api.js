// The "@glinto/api" module plugins import. The full SDK (components, hooks) is built on
// these calls; every call goes to the app, which checks the plugin's capabilities.
const { callSync, callAsync } = globalThis.__glintoApi;

const text = (value, name) => {
  if (typeof value !== "string") throw new TypeError(`${name} must be a string`);
  return value;
};

/** Closes the bar and shows a short message. */
export const showHud = (title) => callAsync("showHud", { title: text(title, "title") });

/** Shows a toast in the bar: `{ style: "success" | "failure", title }`. */
export const showToast = ({ style = "success", title }) =>
  callAsync("showToast", { style, title: text(title, "title") });

/** Closes the bar. */
export const closeBar = () => callAsync("closeBar", {});

/** The clipboard; needs the `clipboard` capability. */
export const clipboard = Object.freeze({
  copy: (value) => callAsync("clipboard.copy", { text: text(value, "text") }),
  readText: () => callAsync("clipboard.readText", {}),
});

/** The values of the plugin's and the command's preferences, defaults filled in. */
export const getPreferenceValues = () => callSync("preferences", {});

/** About the running command and the app. */
export const environment = Object.freeze(callSync("environment", {}));
