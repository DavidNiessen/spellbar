import { Glyph, type GlyphName } from "@spellbar/ui";
import { CircleCheck } from "lucide-react";
import { useEffect, useState } from "react";
import { PRODUCT_NAME } from "../../brand";
import { errorMessage } from "../../ipc/backend";
import { Button, Path } from "../../settings/controls";
import styles from "../Onboarding.module.css";
import type { StepProps } from "../OnboardingApp";
import type { PermissionKind, PermissionStatus } from "../types";
import { StepHeader } from "./StepHeader";

/** How often the permissions are checked while the step is open. */
export const PERMISSION_POLL_MS = 1500;

const PERMISSIONS: Record<
  PermissionKind,
  { glyph: GlyphName; title: string; text: string; optional: boolean; prompts?: boolean }
> = {
  accessibility: {
    glyph: "accessibility",
    title: "Accessibility",
    text: "Move and resize windows, paste clips and snippets, and type expanded text.",
    optional: false,
  },
  inputMonitoring: {
    glyph: "keyboard",
    title: "Input Monitoring",
    text: "Notice snippet keywords as you type. Typing is never stored or sent anywhere.",
    optional: false,
  },
  fullDiskAccess: {
    glyph: "hard-drive",
    title: "Full Disk Access",
    text: "Search folders macOS protects, such as Mail and other apps' data. File search works without it.",
    optional: true,
  },
  contacts: {
    glyph: "users",
    title: "Contacts",
    text: "Find people in search and write or call them. Contacts never leave this Mac.",
    optional: true,
    prompts: true,
  },
  calendars: {
    glyph: "calendar",
    title: "Calendars",
    text: "See your schedule and join your next meeting. Events never leave this Mac.",
    optional: true,
    prompts: true,
  },
};

/** Whether Spellbar works without `permission`, so the step can go on without it. */
export function isOptionalPermission(permission: PermissionKind): boolean {
  return PERMISSIONS[permission].optional;
}

/**
 * The permissions the system asks for (SET-2), requested only when the user asks, with live
 * status: macOS's privacy permissions, or what a Wayland session does not allow.
 */
export function PermissionsStep({ backend, access, onAccess }: StepProps) {
  const [failure, setFailure] = useState<string | null>(null);

  useEffect(() => {
    const poll = () => void backend.systemAccess().then(onAccess, () => {});
    const timer = setInterval(poll, PERMISSION_POLL_MS);
    return () => clearInterval(timer);
  }, [backend, onAccess]);

  if (access?.session === "wayland") return <WaylandLimits />;

  const request = async (permission: PermissionKind) => {
    setFailure(null);
    try {
      const status = await backend.requestPermission(permission);
      if (access) {
        onAccess({
          ...access,
          permissions: access.permissions.map((other) =>
            other.permission === permission ? status : other,
          ),
        });
      }
    } catch (error) {
      setFailure(errorMessage(error));
    }
  };

  return (
    <>
      <StepHeader glyph="shield" title="Allow Access">
        macOS asks before an app may control other apps. Grant what you want to use; {PRODUCT_NAME}{" "}
        asks again when a feature needs it.
      </StepHeader>
      <ul className={styles.permissions}>
        {(access?.permissions ?? []).map((status) => (
          <PermissionRow key={status.permission} status={status} onRequest={request} />
        ))}
      </ul>
      {failure && (
        <p className={styles.problem} role="alert">
          {failure}
        </p>
      )}
    </>
  );
}

function PermissionRow({
  status,
  onRequest,
}: {
  status: PermissionStatus;
  onRequest(permission: PermissionKind): void;
}) {
  const info = PERMISSIONS[status.permission];
  const titleId = `permission-${status.permission}`;
  return (
    <li className={styles.permission} aria-labelledby={titleId} data-granted={status.granted}>
      <span className={styles.permissionIcon} aria-hidden="true">
        <Glyph name={info.glyph} size={18} />
      </span>
      <div className={styles.permissionText}>
        <span id={titleId} className={styles.permissionTitle}>
          {info.title}
          {info.optional && <span className={styles.optional}>Optional</span>}
        </span>
        <span className={styles.permissionDescription}>
          {status.restartNeeded
            ? `Allowed. ${PRODUCT_NAME} starts using it after a restart, which you can do at the end.`
            : info.text}
        </span>
      </div>
      {status.granted ? (
        <span className={styles.granted} role="status">
          <CircleCheck size={16} aria-hidden="true" />
          Allowed
        </span>
      ) : (
        <Button aria-describedby={titleId} onClick={() => onRequest(status.permission)}>
          {/* macOS asks for these itself; the others are granted in System Settings. */}
          {info.prompts ? "Allow Access" : "Open System Settings"}
        </Button>
      )}
    </li>
  );
}

/** Wayland has no permissions to grant, but limits what any app may do to others. */
function WaylandLimits() {
  return (
    <>
      <StepHeader glyph="monitor" title="Your Desktop Uses Wayland">
        Wayland keeps apps apart for your safety, so a few things work differently. Nothing needs to
        be granted.
      </StepHeader>
      <ul className={styles.permissions}>
        <li className={styles.permission}>
          <span className={styles.permissionIcon} aria-hidden="true">
            <Glyph name="keyboard" size={18} />
          </span>
          <div className={styles.permissionText}>
            <span className={styles.permissionTitle}>Hotkey</span>
            <span className={styles.permissionDescription}>
              If the hotkey does not open {PRODUCT_NAME}, add a shortcut in your desktop's keyboard
              settings that runs <Path>spellbar toggle</Path>.
            </span>
          </div>
        </li>
        <li className={styles.permission}>
          <span className={styles.permissionIcon} aria-hidden="true">
            <Glyph name="clipboard" size={18} />
          </span>
          <div className={styles.permissionText}>
            <span className={styles.permissionTitle}>Clipboard history</span>
            <span className={styles.permissionDescription}>
              Copies are read through Xwayland, so copies from some Wayland apps can be missed.
            </span>
          </div>
        </li>
        <li className={styles.permission}>
          <span className={styles.permissionIcon} aria-hidden="true">
            <Glyph name="layout-grid" size={18} />
          </span>
          <div className={styles.permissionText}>
            <span className={styles.permissionTitle}>Text expansion and window layouts</span>
            <span className={styles.permissionDescription}>
              Not available on Wayland yet. Snippets still paste from the bar.
            </span>
          </div>
        </li>
      </ul>
    </>
  );
}
