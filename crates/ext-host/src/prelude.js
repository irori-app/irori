(function(__hostCall, __record, __setTimeout, __clearTimeout) {
    const __hooks = Object.create(null);
    const __listeners = Object.create(null);
    const __jsonParse = JSON.parse;
    const __jsonStringify = JSON.stringify;
    const settings = Object.assign(Object.create(null), __jsonParse(globalThis.__irori_settings_json));
    delete globalThis.__irori_settings_json;

    async function callHost(method, params) {
        if (typeof method !== 'string' || method.length === 0) {
            throw new TypeError('callHost(method, params) requires a non-empty method string');
        }
        const payload = __jsonStringify(params === undefined ? {} : params);
        const raw = await __hostCall(method, payload);
        return __jsonParse(raw);
    }

    function bind(prefix, map) {
        const out = Object.create(null);
        for (const [jsName, rpcName] of Object.entries(map)) {
            out[jsName] = (params) => callHost(prefix + rpcName, params);
        }
        return Object.freeze(out);
    }

    // Bounded timers (min 100ms, max 32 active, auto-cancelled on invocation end).
    globalThis.setTimeout = function setTimeout(fn, ms) {
        if (typeof fn !== 'function') throw new TypeError('setTimeout requires a function');
        const delay = typeof ms === 'number' && Number.isFinite(ms) ? Math.max(100, Math.floor(ms)) : 100;
        return __setTimeout(fn, delay);
    };
    globalThis.clearTimeout = function clearTimeout(id) {
        if (typeof id === 'number') __clearTimeout(id);
    };

    // Pure text & date utilities (0 bytes in main irori binary).
    const MONTHS = Object.freeze({
        jan: 1, january: 1, feb: 2, february: 2, mar: 3, march: 3,
        apr: 4, april: 4, may: 5, jun: 6, june: 6, jul: 7, july: 7,
        aug: 8, august: 8, sep: 9, sept: 9, september: 9, oct: 10, october: 10,
        nov: 11, november: 11, dec: 12, december: 12,
    });

    function cleanTitle(input) {
        if (typeof input !== 'string') return '';
        return input
            .replace(/[\u2122\u00ae\u00a9]/g, '')
            .replace(/\s*\((?:19|20)\d{2}\)\s*$/g, '')
            .replace(/\s*\[[^\]]*\]\s*/g, ' ')
            .replace(/\s+/g, ' ')
            .trim();
    }

    function facetKey(input) {
        if (typeof input !== 'string') return '';
        return cleanTitle(input)
            .normalize('NFKD')
            .replace(/[\u0300-\u036f]/g, '')
            .toLowerCase()
            .replace(/[^a-z0-9]+/g, ' ')
            .trim();
    }

    function sanitizeFilename(input) {
        if (typeof input !== 'string') return '';
        let s = input
            .replace(/[\x00-\x1f\x7f<>:"/\\|?*]+/g, '_')
            .replace(/\s+/g, ' ')
            .trim()
            .replace(/^\.+/, '')
            .replace(/\.+$/, '');
        if (s.length > 180) s = s.slice(0, 180).trim();
        return s || 'file';
    }

    function parseDate(input) {
        if (typeof input !== 'string') return null;
        const s = input.trim();
        if (!s || s.length > 64) return null;
        const make = (y, m, d) => {
            if (y < 1950 || y > 2100) return null;
            if (m !== null && (m < 1 || m > 12)) return null;
            if (d !== null) {
                if (m === null || d < 1 || d > 31) return null;
                const check = new Date(Date.UTC(y, m - 1, d));
                if (check.getUTCFullYear() !== y || check.getUTCMonth() !== m - 1 || check.getUTCDate() !== d) {
                    return null;
                }
            }
            const iso = m === null
                ? String(y)
                : d === null
                    ? `${y}-${String(m).padStart(2, '0')}`
                    : `${y}-${String(m).padStart(2, '0')}-${String(d).padStart(2, '0')}`;
            return Object.freeze({ year: y, month: m, day: d, iso });
        };
        let m = /^(\d{4})(?:-(\d{1,2})(?:-(\d{1,2}))?)?(?:[T\s].*)?$/.exec(s);
        if (m) return make(Number(m[1]), m[2] ? Number(m[2]) : null, m[3] ? Number(m[3]) : null);
        m = /^([A-Za-z]+)\.?\s+(\d{1,2}),?\s+(\d{4})$/.exec(s);
        if (m && MONTHS[m[1].toLowerCase()]) return make(Number(m[3]), MONTHS[m[1].toLowerCase()], Number(m[2]));
        m = /^(\d{1,2})\s+([A-Za-z]+)\.?,?\s+(\d{4})$/.exec(s);
        if (m && MONTHS[m[2].toLowerCase()]) return make(Number(m[3]), MONTHS[m[2].toLowerCase()], Number(m[1]));
        m = /^([A-Za-z]+)\.?\s+(\d{4})$/.exec(s);
        if (m && MONTHS[m[1].toLowerCase()]) return make(Number(m[2]), MONTHS[m[1].toLowerCase()], null);
        return null;
    }

    const library = bind('host.library.', {
        list: 'list',
        query: 'query',
        get: 'get',
        selected: 'selected',
        statsPeriod: 'stats_period',
        update: 'update',
        applyBatch: 'apply_batch',
        undo: 'undo',
        undoList: 'undo_list',
        findByPath: 'find_by_path',
        addLocal: 'add_local',
        removeGame: 'remove_game',
    });

    const storageGame = bind('host.storage.game.', {
        get: 'get',
        set: 'set',
        delete: 'delete',
        list: 'list',
    });

    const storage = Object.freeze({
        get: (p) => callHost('host.kv.get', p),
        set: (p) => callHost('host.kv.set', p),
        delete: (p) => callHost('host.kv.delete', p),
        list: (p) => callHost('host.kv.list', p),
        game: storageGame,
    });

    globalThis.irori = Object.freeze({
        settings: Object.freeze(settings),
        capabilities() {
            return Object.freeze({
                api: 1,
                collectionValues: true,
                paletteSearch: true,
                desktopReview: true,
                eventBus: true,
                dataBus: true,
                peerCommands: true,
            });
        },
        registerHook(name, fn) {
            if (typeof name !== 'string' || typeof fn !== 'function') {
                throw new TypeError('registerHook(name, fn) requires a string and function');
            }
            __hooks[name] = fn;
            if (name.length <= 32) __record(name);
        },
        on(name, fn) {
            if (typeof name !== 'string' || typeof fn !== 'function') {
                throw new TypeError('on(event, fn) requires a string and function');
            }
            if (!__listeners[name]) __listeners[name] = [];
            __listeners[name].push(fn);
            if (name.length <= 32) __record(name);
            return function unsubscribe() {
                const list = __listeners[name];
                if (!list) return;
                const ix = list.indexOf(fn);
                if (ix >= 0) list.splice(ix, 1);
            };
        },
        callHost,
        library,
        games: library,
        categories: bind('host.categories.', {
            list: 'list',
            create: 'create',
            rename: 'rename',
            delete: 'delete',
            update: 'update',
        }),
        smartCategories: bind('host.smart_categories.', {
            list: 'list',
            create: 'create',
            delete: 'delete',
        }),
        statuses: bind('host.statuses.', { list: 'list', create: 'create' }),
        sessions: bind('host.sessions.', { list: 'list', add: 'add', addBatch: 'add_batch' }),
        achievements: bind('host.achievements.', {
            list: 'list',
            getSet: 'get_set',
            import: 'import',
            setSet: 'set_set',
            updateLive: 'update_live',
        }),
        launch: bind('host.launch.', {
            running: 'running',
            start: 'start',
            stop: 'stop',
            install: 'install',
            uninstall: 'uninstall',
        }),
        downloads: bind('host.downloads.', { list: 'list', pause: 'pause', resume: 'resume' }),
        data: bind('host.data.', {
            set: 'set',
            setGame: 'set_game',
            setMany: 'set_many',
            publishList: 'publish_list',
            read: 'read',
        }),
        ext: bind('host.ext.', { capabilities: 'capabilities', run: 'run', emit: 'emit' }),
        peers: bind('host.peers.', { status: 'status', publish: 'publish', read: 'read' }),
        kv: bind('host.kv.', { get: 'get', set: 'set', delete: 'delete', list: 'list' }),
        storage,
        ids: bind('host.ids.', { get: 'get', set: 'set', delete: 'delete', find: 'find', list: 'list' }),
        secrets: bind('host.secrets.', { get: 'get', set: 'set', delete: 'delete', list: 'list', has: 'has' }),
        settingsApi: bind('host.settings.', { get: 'get', all: 'all', getSecret: 'get_secret' }),
        http: bind('host.http.', { fetch: 'fetch', request: 'fetch', get: 'fetch', post: 'fetch', local: 'local' }),
        files: bind('host.files.', {
            read: 'read',
            list: 'list',
            stat: 'stat',
            pick: 'pick',
            saveAs: 'save_as',
            readText: 'read_text',
            readBytes: 'read_bytes',
            readJson: 'read_json',
            writeText: 'write_text',
            mkdir: 'mkdir',
            space: 'space',
            findPrograms: 'find_programs',
            trash: 'trash',
            moveDir: 'move_dir',
        }),
        assets: bind('host.assets.', { list: 'list', readText: 'read_text', readBytes: 'read_bytes' }),
        auth: bind('host.auth.', { webLogin: 'web_login', oauth: 'oauth', openBrowser: 'open_browser' }),
        images: bind('host.images.', { palette: 'palette', render: 'render' }),
        system: bind('host.system.', { hardware: 'hardware' }),
        emulators: bind('host.emulators.', { list: 'list' }),
        ui: bind('host.ui.', {
            notify: 'notify',
            confirm: 'confirm',
            prompt: 'prompt',
            choose: 'choose',
            copy: 'copy',
            openSurface: 'open_surface',
            view: 'view',
            setView: 'set_view',
            runAction: 'run_action',
            navigate: 'navigate',
            info: 'info',
            capabilities: 'capabilities',
        }),
        text: Object.freeze({ cleanTitle, facetKey, sanitizeFilename }),
        date: Object.freeze({ parse: parseDate }),
    });

    return async function(hook, payloadJson) {
        const fn = __hooks[hook];
        const list = __listeners[hook];
        if (typeof fn !== 'function' && (!list || list.length === 0)) {
            return "null";
        }
        const payload = __jsonParse(payloadJson);
        let out = undefined;
        if (typeof fn === 'function') {
            out = await fn(payload);
        }
        if (list && list.length > 0) {
            const snapshot = list.slice();
            for (const listener of snapshot) {
                const res = await listener(payload);
                if (res !== undefined) out = res;
            }
        }
        const encoded = __jsonStringify(out === undefined ? null : out);
        return encoded === undefined ? "null" : encoded;
    };
})
