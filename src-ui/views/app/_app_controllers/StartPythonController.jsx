import { invoke } from "@tauri-apps/api/core";
import { Command } from "@tauri-apps/plugin-shell";
import { useEffect, useRef } from "react";

import { useStdoutToPython } from "@useStdoutToPython";
import { useReceiveRoutes } from "@useReceiveRoutes";
import { store, useStore_SelectableFontFamilyList } from "@store";
import { arrayToObject, IS_LINUX } from "@utils";

import {
    useNotificationStatus,
} from "@logics_common";

export const StartPythonController = () => {
    const { asyncStartPython } = useStartPython();
    const hasRunRef = useRef(false);
    const watchdogIntervalIdRef = useRef(null);
    const { asyncFetchFonts } = useAsyncFetchFonts();
    const { asyncStdoutToPython } = useStdoutToPython();

    useEffect(() => {
        if (hasRunRef.current) {
            return () => {
                if (watchdogIntervalIdRef.current !== null) {
                    clearInterval(watchdogIntervalIdRef.current);
                    watchdogIntervalIdRef.current = null;
                }
            };
        }

        // StrictMode で effect が再実行されても sidecar 起動を二重化しない。
        // 非同期処理の完了前に cleanup が走るため、interval ID は effect の
        // ローカル変数ではなく ref で保持する。
        hasRunRef.current = true;
        const startPython = async () => {
            try {
                await asyncStartPython();
                if (watchdogIntervalIdRef.current === null) {
                    watchdogIntervalIdRef.current = startFeedingToWatchDogController(asyncStdoutToPython);
                }
                asyncFetchFonts();
            } catch (err) {
                console.error(err);
            }
        };
        startPython();

        return () => {
            if (watchdogIntervalIdRef.current !== null) {
                clearInterval(watchdogIntervalIdRef.current);
                watchdogIntervalIdRef.current = null;
            }
        };
    }, []);

    return null;
};

const useStartPython = () => {
    const { receiveRoutes } = useReceiveRoutes();
    const { showNotification_Success, showNotification_Error } = useNotificationStatus();

    const asyncStartPython = async () => {
        // Linux: the AppImage's AppRun puts its usr/lib on LD_LIBRARY_PATH; the backend links through its
        // rpath, and the programs it starts (speech with the host's Vulkan driver, xdg-open) need the host's
        // libraries. shortcut: a user-set LD_LIBRARY_PATH is dropped too, keep the part after AppRun's entries if that is ever needed
        const command = Command.sidecar("bin/VRCT-sidecar", [], IS_LINUX ? { env: { LD_LIBRARY_PATH: "" } } : undefined);
        command.on("error", error => console.error(`error: "${error}"`));
        const showFatalError = (line) => showNotification_Error(
            `An error occurred. Please restart VRCT or contact the developers. The last line:${JSON.stringify(line)}`, { hide_duration: null }
        );
        // Linux: a backend that cannot start may exit without a stderr line (e.g. no _internal: exit 1,
        // the trace is in <data dir>/error.log); without a notice the splash would stay up
        let is_stderr_reported = false;
        if (IS_LINUX) {
            command.on("close", ({ code, signal }) => {
                if ((code !== 0 || signal !== null) && !is_stderr_reported) showFatalError(`exit code ${code}, signal ${signal}`);
            });
        }
        command.stdout.on("data", (line) => {
            // Windows上のPython(CRLF)とTauriのread_line(\rまたは\nで区切る仕様)により、
            // バッファ境界等で改行単体('\n')が空行として渡ることがある。
            // JSON内の改行はエスケープされるためデータ欠落ではなく、パースエラーを防ぐため空行はスキップする。
            if (typeof line === "string" && line.trim() === "") {
                console.debug("Empty line received from sidecar stdout:", JSON.stringify(line));
                return;
            }

            let parsed_data = "";
            try {
                parsed_data = JSON.parse(line);
                receiveRoutes(parsed_data);
            } catch (error) {
                console.log(error, line);
            }
        });
        command.stderr.on("data", line => {
            // Python の warnings.warn() は既定で stderr に書き出される。良性の警告
            // (FutureWarning 等: 依存ライブラリの将来非互換の予告など) まで致命的な
            // エラー通知に昇格させると、実際にはクラッシュしていないのに
            // 「An error occurred」ダイアログが出てしまう。警告行はログに残すだけにする。
            if (typeof line === "string" && /\b[A-Za-z]*Warning: /.test(line)) {
                console.warn("stderr (warning, ignored)", line);
                return;
            }
            is_stderr_reported = true;
            showFatalError(line);
            console.error("stderr", line);
        });
        const backend_subprocess = await command.spawn();
        store.backend_subprocess = backend_subprocess;
    };

    return { asyncStartPython };
};

const useAsyncFetchFonts = () => {
    const { updateSelectableFontFamilyList } = useStore_SelectableFontFamilyList();
    const asyncFetchFonts = async () => {
        try {
            let fonts = await invoke("get_font_list");
            fonts = fonts.sort((a, b) => a.localeCompare(b, undefined, { sensitivity: "base" }));
            updateSelectableFontFamilyList(arrayToObject(fonts));
        } catch (error) {
            console.error("Error fetching fonts:", error);
        }
    };
    return { asyncFetchFonts };
};

const startFeedingToWatchDogController = (asyncStdoutToPython) => {
    return setInterval(() => {
        asyncStdoutToPython("/run/feed_watchdog");
    }, 20000); // 20000ミリ秒 = 20秒
};
