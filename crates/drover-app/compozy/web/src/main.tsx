import { RouterProvider, createRouter } from "@tanstack/react-router";
import { StrictMode } from "react";
import ReactDOM from "react-dom/client";

import { TooltipProvider, UIProvider } from "@compozy/ui";

import { installDroverBridge, seedDeskFocus } from "./integrations/drover-bridge";
import { installRejectGate } from "./integrations/bridge-reject-gate-dialog";
import { mountLaunchMenu } from "./integrations/launch-menu/launcher";
import { restoreScrollOutsideShell } from "@/lib/router-scroll-restoration";
import { setActiveWorkspaceId } from "@/systems/workspace";
import { ThemeToaster, installThemeRuntime } from "@/systems/theme";
import type { TopbarRouteContext } from "@/types/topbar";
import { routeTree } from "./routeTree.gen";

import { getContext } from "./integrations/tanstack-query/root-context";
import { Provider as TanStackQueryProvider } from "./integrations/tanstack-query/root-provider";

import "./styles.css";

// drover's transport bridge (BACKLOG 0.6): installed BEFORE the router
// renders — their client resolves fetch at call time, so the wrap holds
// for every route loader. Integration imports only — no components,
// no styles (the iron rule). The one exception is the launch menu right
// below: the owner asked for a menu at once, at scale (2026-12-30), and
// it is drover's surface — built from THEIR tokens, opening THEIR apps.
installDroverBridge();
// The reject gate (0.18 piece 8): their dashboard's destructive Reject
// asks the palette's question first — same boot moment, their components
// untouched.
installRejectGate();
mountLaunchMenu();

// The desk is the default destination (709): their palette's tool verbs
// bind to the FOCUSED project and a fresh profile sits in All+User —
// `workspaceId === null` refuses every invoke before the wire ("This
// project is still connecting…"). The seed answers "has any project ever
// been picked" and focuses the fleet's one desk through their OWN store
// action — persistence and side effects stay theirs. Once the operator
// picks anything (theirs or ours), the seed never fires again.
if (seedDeskFocus(typeof localStorage === "undefined" ? null : localStorage)) {
  setActiveWorkspaceId("drover");
}

const TanStackQueryProviderContext = getContext();
// No `defaultViewTransition`: the router cannot tell an in-window drill from a
// window focus change, and its callback resolves before React commits. The OS
// window-manager runtime owns view transitions (`runViewTransition`).
const router = createRouter({
  routeTree,
  context: {
    ...TanStackQueryProviderContext,
  },
  defaultPreload: "intent",
  defaultStructuralSharing: true,
  defaultPreloadStaleTime: 0,
});
// Not a `createRouter` option: there it would track scroll on shell routes, which never restore.
restoreScrollOutsideShell(router);

declare module "@tanstack/react-router" {
  interface Register {
    router: typeof router;
  }

  interface RouteContext {
    /**
     * Static topbar metadata declared by every TanStack Router route's
     * `beforeLoad`. The shell resolves the deepest label into the Topbar H1
     * and earlier labels into breadcrumb ancestry.
     */
    topbar?: TopbarRouteContext;
  }
}

// Keeps <html> painted with the resolved theme (the boot script set it pre-paint).
installThemeRuntime();

const rootElement = document.getElementById("app");
if (rootElement && !rootElement.innerHTML) {
  const root = ReactDOM.createRoot(rootElement);
  root.render(
    <StrictMode>
      <UIProvider reducedMotion="user">
        <TooltipProvider>
          <TanStackQueryProvider {...TanStackQueryProviderContext}>
            <RouterProvider router={router} />
          </TanStackQueryProvider>
          {/* Top-right, clear of the menubar: the shell's floating-chrome
              region, and the one corner the dock never occupies. */}
          <ThemeToaster
            expand
            position="top-right"
            visibleToasts={5}
            offset={{ top: "3rem", right: "0.75rem" }}
          />
        </TooltipProvider>
      </UIProvider>
    </StrictMode>
  );
}
