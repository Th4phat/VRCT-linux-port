import { useEffect } from "react";
import { useHotkeys, global_shortcuts_available } from "@logics_configs";
import { useIsBackendReady, useIsSoftwareUpdating, useIsVrctAvailable } from "@logics_common";

export const GlobalHotKeyController = () => {
    const { currentIsBackendReady } = useIsBackendReady();
    const { currentIsSoftwareUpdating } = useIsSoftwareUpdating();
    const { registerShortcuts, unregisterAll } = useHotkeys();

    const { currentIsVrctAvailable } = useIsVrctAvailable();

    useEffect(() => {
        const is_backend_ready = currentIsBackendReady.data;
        const is_software_updating = currentIsSoftwareUpdating.data;
        const is_vrct_available = currentIsVrctAvailable.data;

        if (is_vrct_available && is_backend_ready && !is_software_updating) {
            global_shortcuts_available.then(available => available && registerShortcuts());
        } else {
            unregisterAll();
        }
    }, [currentIsBackendReady.data, currentIsSoftwareUpdating.data, currentIsVrctAvailable.data]);

    return null;
};