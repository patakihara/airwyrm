<script context="module" lang="ts">
    // What Discover showed when it was left, for coming back to it.
    let kept: Record<string, any> | null = null;
</script>

<script lang="ts">
    import { _ } from "svelte-i18n";
    import { onDestroy, onMount } from "svelte";
    import { fade, fly } from "svelte/transition";
    import {
        getListenbrainzToken,
        addExternalTrack,
        getTrackById,
        type Track,
        type Album,
        type Artist,
    } from "$lib/api/tauri";
    import {
        globalProviders,
        providersStore,
        type MetadataTrackItem,
        type MetadataAlbumItem,
        type MetadataArtistItem,
    } from "$lib/plugins/providers";
    import { playTracks, isPlaying } from "$lib/stores/player";
    import { addToast } from "$lib/stores/toast";
    import { contextMenu } from "$lib/stores/ui";
    import {
        buildAlbumContextMenu,
        buildArtistContextMenu,
    } from "$lib/menus/contextMenus";
    import {
        goToArtistDetail,
        goToAlbumDetail,
        currentView,
    } from "$lib/stores/view";
    import {
        albums as libraryAlbums,
        addExternalTrackToLibrary,
    } from "$lib/stores/library";
    import { isMobile, registerBackHandler } from "$lib/stores/mobile";
    import TrackList from "./track-list/TrackList.svelte";
    import AlbumGrid from "./AlbumGrid.svelte";
    import ArtistGrid from "./ArtistGrid.svelte";
    import Icon from "$lib/components/Icon.svelte";
    import SearchResults, { type SectionKey } from "./SearchResults.svelte";
    import {
        addQueryToHistory,
        clearHistory,
        removeHistoryItem,
        resolvedSearchHistory,
        searchQuery,
        searchResults,
        type ResolvedHistoryEntry,
    } from "$lib/stores/search";
    import { goBack, goToItem, goToPlaylistDetail, goToRequests } from "$lib/stores/view";
    import { artUrl, refKey, session, startSignIn, type Found, type Part, type RequestRef } from "$lib/auralis/api";
    import { askFor, find, forget, found, foundError, finding, made, outside, rowOf } from "$lib/auralis/found";
    import { songsBy } from "$lib/auralis/artist";
    import { albumPage, songTrack } from "$lib/auralis/provider";
    import { playingKey } from "$lib/auralis/play";
    import { requestFor, requests, statusWords, watchRequests } from "$lib/auralis/requests";
    import { itemMenu, playCard } from "$lib/auralis/spoken";
    import ItemRow from "$lib/auralis/ItemRow.svelte";
    import Finding from "$lib/auralis/Finding.svelte";
    import OutsideRows from "$lib/auralis/OutsideRows.svelte";
    import SongRows from "$lib/auralis/SongRows.svelte";

    type Tab = "all" | "tracks" | "albums" | "artists" | "books" | "podcasts";
    type SearchState = "idle" | "loading" | "done" | "error";

    let activeTab: Tab = "all";
    let searchInput = "";
    let searchTimer: ReturnType<typeof setTimeout> | null = null;
    let lastQuery = "";
    let selectedProviderId = "all";

    // Results
    let trackResults: MetadataTrackItem[] = [];
    let albumResults: MetadataAlbumItem[] = [];
    let artistResults: MetadataArtistItem[] = [];
    let searchState: SearchState = "idle";
    let errorMsg = "";

    // Navigation stack inside Discover: the search, then albums
    interface NavSearch {
        type: "search";
        title?: string;
    }
    interface NavAlbum {
        type: "album";
        albumId: string;
        providerId?: string;
        title?: string;
        artist?: string;
        cover_url?: string;
        album?: MetadataAlbumItem;
    }
    type NavItem = NavSearch | NavAlbum;

    let navStack: NavItem[] = [{ type: "search", title: "Search" }];
    $: currentNav = navStack[navStack.length - 1] || { type: "search" };

    // Detail States
    let currentAlbumDetail: MetadataAlbumItem | null = null;
    let albumLoading = false;

    // Playback state
    let loadingStreamId: string | null = null;

    // Save-to-library state
    // Tracks which discover items have been saved (by external_id/id/title key)
    let savedDiscoverKeys = new Set<string>();
    let savingId: string | null = null;
    let isSavingAlbum = false;

    $: isCurrentAlbumSaved =
        !!currentAlbumDetail &&
        (findLocalAlbumId(currentAlbumDetail.title) !== undefined ||
            (currentAlbumDetail.tracks?.length
                ? currentAlbumDetail.tracks.every((t) => isTrackSaved(t))
                : false));

    function discoverTrackKey(track: MetadataTrackItem): string {
        return track.external_id || track.id || track.title;
    }

    function isTrackSaved(track: MetadataTrackItem): boolean {
        return savedDiscoverKeys.has(discoverTrackKey(track));
    }

    async function saveTrackToLibrary(
        track: MetadataTrackItem,
        fallbackAlbum?: string,
        fallbackCover?: string,
        fallbackArtist?: string,
    ) {
        const key = discoverTrackKey(track);
        if (savingId === key) return;
        savingId = key;

        // Optimistic UI
        savedDiscoverKeys.add(key);
        savedDiscoverKeys = new Set(savedDiscoverKeys);

        try {
            const sourceType =
                track.source_type ||
                (track.provider_id === "musicbrainz"
                    ? "musicbrainz"
                    : track.provider_id || "plugin");

            const finalAlbum = track.album || fallbackAlbum || undefined;
            const finalCover = track.cover_url || fallbackCover || undefined;
            const finalArtist = track.artist || fallbackArtist || "Unknown Artist";

            const dbId = await addExternalTrack({
                title: track.title,
                artist: finalArtist,
                album: finalAlbum,
                duration: track.duration ?? undefined,
                cover_url: finalCover,
                source_type: sourceType,
                external_id: track.external_id || track.id,
                track_number: track.track_number ?? undefined,
                disc_number: track.disc_number ?? undefined,
                stream_url: track.preview_url || undefined,
            });

            // Fetch the authoritative track record from SQLite DB
            // This contains the real album_id and date_added generated on insert
            const savedTrack = await getTrackById(dbId);
            if (savedTrack) {
                if (!savedTrack.cover_url && finalCover) {
                    savedTrack.cover_url = finalCover;
                }
                addExternalTrackToLibrary(savedTrack);
            } else {
                const libraryTrack = toAudionTrack(
                    track,
                    fallbackAlbum,
                    fallbackCover,
                    fallbackArtist,
                );
                addExternalTrackToLibrary({ ...libraryTrack, id: dbId });
            }

            addToast("Saved to library", "success");
        } catch (e) {
            console.error("[Discover] saveTrackToLibrary failed:", e);
            savedDiscoverKeys.delete(key);
            savedDiscoverKeys = new Set(savedDiscoverKeys);
            addToast("Failed to save track", "error");
        } finally {
            savingId = null;
        }
    }

    async function saveAlbumToLibrary(album: MetadataAlbumItem) {
        if (!album || !album.tracks || album.tracks.length === 0) {
            addToast("No tracks in album to save", "error");
            return;
        }
        if (isSavingAlbum) return;
        isSavingAlbum = true;

        try {
            let savedCount = 0;
            for (const track of album.tracks) {
                await saveTrackToLibrary(
                    track,
                    album.title,
                    album.cover_url,
                    album.artist,
                );
                savedCount++;
            }
            addToast(`Saved "${album.title}" (${savedCount} tracks)`, "success");
        } catch (e) {
            console.error("[Discover] saveAlbumToLibrary failed:", e);
            addToast("Failed to save some tracks from album", "error");
        } finally {
            isSavingAlbum = false;
        }
    }

    // Active providers
    $: activeMetadataProviders = $providersStore.filter(
        (p) => p.type === "metadata" && p.enabled,
    );
    $: activeStreamProviders = $providersStore.filter(
        (p) => p.type === "stream" && p.enabled,
    );

    // Local library lookup sets (lowercased)
    $: localAlbumMap = new Map(
        $libraryAlbums.map((a) => [a.name.toLowerCase(), a.id]),
    );

    function findLocalAlbumId(title?: string): number | undefined {
        if (!title) return undefined;
        return localAlbumMap.get(title.toLowerCase());
    }

    function debounceSearch() {
        if (searchTimer) clearTimeout(searchTimer);
        // The library answers at once; what is outside it, when typing pauses.
        searchQuery.set(searchInput.trim());
        if (!searchInput.trim()) resetSearch();
        else searchTimer = setTimeout(() => executeSearch(true), 300);
    }

    function resetSearch() {
        if (searchTimer) clearTimeout(searchTimer);
        searchInput = "";
        lastQuery = "";
        trackResults = [];
        albumResults = [];
        artistResults = [];
        searchState = "idle";
        navStack = [{ type: "search", title: "Search" }];
        searchQuery.set("");
        forget();
    }

    function searchFor(query: string) {
        searchInput = query;
        addQueryToHistory(query);
        executeSearch();
    }

    // The desktop title bar has a search box of its own: here it searches Discover.
    $: followTitleBar($searchQuery);
    function followTitleBar(query: string) {
        if (!query || $currentView.type !== "discover" || query === searchInput.trim()) return;
        searchInput = query;
        debounceSearch();
    }

    // Auralis ==============================================================
    const LIBRARY_SECTIONS: SectionKey[] = ["tracks", "albums", "artists", "playlists"];
    const HIDDEN: Record<Tab, SectionKey[]> = {
        all: [],
        tracks: ["albums", "artists", "playlists"],
        albums: ["tracks", "artists", "playlists"],
        artists: ["tracks", "albums", "playlists"],
        books: LIBRARY_SECTIONS,
        podcasts: LIBRARY_SECTIONS,
    };
    const SPOKEN: Record<Tab, Found["kind"][]> = {
        all: ["book", "show", "episode"], tracks: [], albums: [], artists: [], books: ["book"], podcasts: ["show", "episode"],
    };
    const TOP = 5;

    $: withAuralis = $session.signed_in && (selectedProviderId === "all" || selectedProviderId === "auralis");
    /** The providers whose rows Auralis does not have already. */
    $: plugins = selectedProviderId !== "all" ? [] : activeMetadataProviders.map((p) => p.id).filter((id) => id !== "auralis" && id !== "musicbrainz");
    $: ownFound = withAuralis ? $found : null;
    $: waiting = new Set(withAuralis ? $finding : []);
    $: ownArtists = (ownFound?.artists ?? []).map((a): MetadataArtistItem => ({ id: a.name, name: a.name, avatar_url: artUrl(a.art) ?? undefined }));
    $: shownArtists = [...ownArtists, ...artistResults].filter((a, i, all) => all.findIndex((b) => b.name === a.name) === i);
    const PART: Partial<Record<Tab, Part>> = { tracks: "songs", albums: "albums", artists: "artists", books: "books", podcasts: "podcasts" };
    $: ownSpoken = (ownFound?.results ?? []).filter((r) => SPOKEN[activeTab].includes(r.kind));
    $: ownMusic = LIBRARY_SECTIONS.some((key) => !HIDDEN[activeTab].includes(key) && $searchResults[key].length > 0);
    // On the page of everything each section says for itself that it is still looking.
    $: findingMore = (withAuralis ? plugins.length > 0 : true) && searchState === "loading"
        || (activeTab !== "all" && waiting.has(PART[activeTab]!));
    $: nothingFound =
        searchState === "done" && !findingMore && waiting.size === 0 && !$foundError && !ownMusic && ownSpoken.length === 0 &&
        (!["all", "tracks"].includes(activeTab) || (!ownFound?.songs.length && trackResults.length === 0)) &&
        (!["all", "albums"].includes(activeTab) || (!ownFound?.albums.length && albumResults.length === 0)) &&
        (!["all", "artists"].includes(activeTab) || shownArtists.length === 0) &&
        (!["all", "books"].includes(activeTab) || !ownFound?.books.length) &&
        (!["all", "podcasts"].includes(activeTab) || !ownFound?.podcasts.length);

    function openSpoken(r: Found) {
        addQueryToHistory(lastQuery);
        goToItem(refKey(r.ref));
    }

    function openRequestable(row: { title: string; art: string | null; ref: RequestRef }) {
        addQueryToHistory(lastQuery);
        const { youtubeAlbumId, mbid } = row.ref.target.ids;
        navigateToAlbum(youtubeAlbumId ?? mbid, row.title, row.ref.target.creator || undefined, "auralis", artUrl(row.art) ?? undefined);
    }

    function pickHistory(entry: ResolvedHistoryEntry) {
        if (entry.type === "album" && entry.id !== undefined) goToAlbumDetail(entry.id);
        else if (entry.type === "playlist" && entry.id !== undefined) goToPlaylistDetail(entry.id, entry.label);
        else searchFor(entry.query ?? entry.label);
    }

    // The album whose page is open, as something to request: just as the search gave it, or by its MusicBrainz id.
    /** What asks for the album shown; none when the library holds it. */
    let albumRef: RequestRef | null = null;
    $: albumOwned = !!currentAlbumDetail && $libraryAlbums.some(
        (a) => a.name.toLowerCase() === currentAlbumDetail!.title.toLowerCase()
            && (a.artist ?? "").toLowerCase() === currentAlbumDetail!.artist.toLowerCase(),
    );
    $: albumRequest = ((): { status: any; progress: number | null; reason: string | null } | null => {
        if (!albumRef) return null;
        const live = requestFor($requests, $made[rowOf(albumRef)], true, "album", albumRef.target.title, albumRef.target.creator);
        const said = outside("albums", $found, $requests, $made).find((a) => rowOf(a.ref) === rowOf(albumRef!));
        return live ?? (said?.status ? said : null);
    })();
    let asking = false;
    async function requestAlbum() {
        if (!albumRef || asking) return;
        asking = true;
        try {
            await askFor(albumRef);
        } finally {
            asking = false;
        }
    }

    function handleKeydown(e: KeyboardEvent) {
        if (e.key === "Enter") {
            if (searchTimer) clearTimeout(searchTimer);
            if (searchInput.trim()) addQueryToHistory(searchInput);
            executeSearch();
        }
    }

    async function executeSearch(typing = false) {
        const q = searchInput.trim();
        if (!q || q.length < 2) return;
        lastQuery = q;

        // Reset to search view when initiating a new search
        navStack = [{ type: "search", title: "Search" }];
        searchState = "loading";
        errorMsg = "";
        searchQuery.set(q);
        if (withAuralis) void find(q, { typing: typing === true });
        // MusicBrainz knows every album there is: without anything to play or request them by, they are no use here.
        if (!$session.signed_in && activeStreamProviders.length === 0) {
            trackResults = [];
            albumResults = [];
            artistResults = [];
            searchState = "done";
            return;
        }

        try {
            const searchType =
                activeTab === "tracks"
                    ? "track"
                    : activeTab === "albums"
                      ? "album"
                      : activeTab === "artists"
                        ? "artist"
                        : "all";

            // Auralis finds what MusicBrainz would, sooner, and shows it by itself: only a plugin's rows are missing.
            const answers = await Promise.all(
                (withAuralis ? plugins : [selectedProviderId]).map((id) =>
                    globalProviders.searchProviderMetadata(id, q, withAuralis ? "all" : searchType, 1),
                ),
            );
            const res = {
                tracks: answers.flatMap((one) => one.tracks || []),
                albums: answers.flatMap((one) => one.albums || []),
                artists: answers.flatMap((one) => one.artists || []),
            };

            if (q !== lastQuery) return;
            trackResults = res.tracks;
            albumResults = res.albums;
            artistResults = res.artists;
            searchState = "done";
        } catch (e) {
            if (q !== lastQuery) return;
            console.error("[Discover] Search failed:", e);
            errorMsg = String(e);
            searchState = "error";
        }
    }

    function switchTab(tab: Tab) {
        if (tab === activeTab) return;
        activeTab = tab;
        // Auralis's answer is for every tab.
        if (searchInput.trim().length >= 2 && !withAuralis) {
            executeSearch();
        }
    }

    function handleProviderChange(e: Event) {
        const target = e.target as HTMLSelectElement;
        selectedProviderId = target.value;
        if (searchInput.trim().length >= 2) {
            executeSearch();
        }
    }

    // Navigation methods
    function pushNav(item: NavItem) {
        navStack = [...navStack, item];
        if (item.type === "album") {
            loadAlbum(item);
        }
    }

    function popNav() {
        if (navStack.length > 1) {
            navStack = navStack.slice(0, -1);
            const top = navStack[navStack.length - 1];
            if (top.type === "album") {
                loadAlbum(top);
            }
        }
    }

    function goToBreadcrumb(index: number) {
        if (index < navStack.length - 1) {
            navStack = navStack.slice(0, index + 1);
            const top = navStack[navStack.length - 1];
            if (top.type === "album") {
                loadAlbum(top);
            }
        }
    }

    function navigateToAlbum(
        albumId?: string,
        title?: string,
        artist?: string,
        providerId?: string,
        coverUrl?: string,
    ) {
        if (!albumId && !title) return;
        const id = albumId || `title-${encodeURIComponent(title || "")}`;
        pushNav({
            type: "album",
            albumId: id,
            providerId,
            title: title || "Album",
            artist,
            cover_url: coverUrl,
        });
    }

    // An artist has one page, wherever it is opened from.
    function openArtist(meta: { id?: string; provider_id?: string } | undefined, name?: string) {
        if (name) goToArtistDetail(name, meta?.provider_id === "musicbrainz" ? meta.id : undefined);
    }

    const OUTSIDE_ID = /^(?:MPREb_[\w-]+|[0-9a-f-]{36})$/i;

    async function loadAlbum(entry: NavAlbum) {
        const opened = entry;
        const gone = () => currentNav !== opened;
        currentAlbumDetail = null;
        albumRef = null;
        albumLoading = true;
        try {
            if ($session.signed_in && OUTSIDE_ID.test(entry.albumId)) {
                try {
                    const { page, ref } = await albumPage(entry.albumId, entry.title, entry.artist);
                    if (gone()) return;
                    albumRef = ref;
                    currentAlbumDetail = { ...page, cover_url: page.cover_url || entry.cover_url };
                    return;
                } catch (e) {
                    // An album only MusicBrainz knows has no songs to play, but it can be asked for.
                    if (gone()) return;
                    if (!entry.albumId.startsWith("MPREb_")) {
                        albumRef = { medium: "album", target: { title: entry.title ?? "", creator: entry.artist || null, ids: { mbid: entry.albumId } } };
                        entry = { ...entry, providerId: "musicbrainz" };
                    }
                }
            }
            const data = await globalProviders.getAlbum(
                entry.albumId,
                entry.providerId,
            );
            if (gone()) return;
            if (data) {
                currentAlbumDetail = {
                    ...data,
                    title: data.title || entry.title || "Unknown Album",
                    artist: data.artist || entry.artist || "Unknown Artist",
                    cover_url: data.cover_url || entry.cover_url,
                };
            } else {
                // Fallback shell
                currentAlbumDetail = {
                    id: entry.albumId,
                    title: entry.title || "Unknown Album",
                    artist: entry.artist || "Unknown Artist",
                    cover_url: entry.cover_url,
                    tracks: [],
                };
            }
        } catch (e) {
            console.error("[Discover] loadAlbum error:", e);
            currentAlbumDetail = {
                id: entry.albumId,
                title: entry.title || "Unknown Album",
                artist: entry.artist || "Unknown Artist",
                cover_url: entry.cover_url,
                tracks: [],
            };
        } finally {
            if (!gone()) albumLoading = false;
        }
    }

    function hashString(str: string): number {
        let hash = 0;
        for (let i = 0; i < str.length; i++) {
            hash = (hash << 5) - hash + str.charCodeAt(i);
            hash |= 0;
        }
        return hash;
    }

    function toAudionTrack(
        track: MetadataTrackItem,
        fallbackAlbum?: string,
        fallbackCover?: string,
        fallbackArtist?: string,
    ): Track {
        let durationSec = track.duration || 0;
        if (durationSec > 10000) durationSec = Math.round(durationSec / 1000);

        const safeId =
            -(
                Math.abs(
                    hashString(
                        String(track.id || track.external_id || track.title),
                    ),
                ) % 9000000
            ) - 1000000;

        const sourceType =
            track.source_type ||
            (track.provider_id === "musicbrainz"
                ? "musicbrainz"
                : track.provider_id || "plugin");

        const path =
            track.preview_url ||
            (track.external_id ? `${sourceType}://${track.external_id}` : "") ||
            `plugin://${sourceType}`;

        const chosenArtist = track.artist || fallbackArtist || "Unknown Artist";
        const chosenAlbum = track.album || fallbackAlbum || "Unknown Album";
        const chosenCover = track.cover_url || fallbackCover || null;

        return {
            id: safeId,
            path,
            title: track.title || "Unknown Title",
            artist: chosenArtist,
            artists: chosenArtist ? [chosenArtist] : [],
            album: chosenAlbum,
            track_number: track.track_number ?? null,
            duration: durationSec || null,
            album_id: null,
            format: track.format || "STREAM",
            bitrate: track.bitrate || 0,
            source_type: sourceType,
            external_id: track.external_id || track.id,
            cover_url: chosenCover,
            disc_number: track.disc_number ?? null,
            date_added: new Date().toISOString(),
        };
    }

    // Native TrackList / AlbumGrid / ArtistGrid adapters
    let discoverAlbumMeta = new Map<number, MetadataAlbumItem>();
    let discoverArtistMeta = new Map<string, MetadataArtistItem>();

    function toNativeAlbum(
        item: MetadataAlbumItem,
        fallbackArtist?: string,
    ): Album {
        const syntheticId = -(Math.abs(hashString(`${item.provider_id || ""}:${item.id}:${item.title}`)) % 9000000) - 1;
        const artistName = item.artist || fallbackArtist || "";
        const enriched: MetadataAlbumItem = { ...item, artist: artistName };
        discoverAlbumMeta.set(syntheticId, enriched);
        return {
            id: syntheticId,
            name: item.title,
            artist: artistName || null,
            art_data: null,
        };
    }

    function toNativeArtist(item: MetadataArtistItem): Artist {
        discoverArtistMeta.set(item.name, item);
        return {
            name: item.name,
            track_count: item.tracks?.length || 0,
            album_count: item.albums?.length || 0,
        };
    }

    $: nativeSearchTracks = trackResults.map((t) => toAudionTrack(t));
    $: nativeSearchTopTracks = nativeSearchTracks.slice(0, 5);
    $: nativeSearchAlbums = albumResults.map((a) => toNativeAlbum(a));
    $: nativeSearchTopAlbums = nativeSearchAlbums.slice(0, 6);
    // One card per name: the grid keys its cards by it.
    $: nativeSearchArtists = shownArtists
        .map((a) => toNativeArtist(a));
    $: nativeSearchTopArtists = nativeSearchArtists.slice(0, 6);
    $: nativeAlbumTracks = (currentAlbumDetail?.tracks || []).map((t) =>
        toAudionTrack(
            t,
            currentAlbumDetail?.title,
            currentAlbumDetail?.cover_url,
            currentAlbumDetail?.artist,
        ),
    );
    async function handleDiscoverTrackPlay(
        track: Track,
        index: number,
        sortedTracks: Track[],
    ) {
        if (
            track.source_type === "musicbrainz" &&
            activeStreamProviders.length === 0
        ) {
            await playViaListenBrainz({
                id: track.external_id || String(track.id),
                external_id: track.external_id || undefined,
                title: track.title || "Unknown Title",
                artist: track.artist || "Unknown Artist",
                album: track.album || undefined,
                duration: track.duration || undefined,
                cover_url: track.cover_url || undefined,
                source_type: track.source_type || undefined,
            });
            return;
        }
        playTracks(sortedTracks, index);
    }

    function handleDiscoverTrackGoToAlbum(track: Track) {
        if (track.album_id) {
            goToAlbumDetail(track.album_id);
            return;
        }
        if (track.album) {
            navigateToAlbum(
                undefined,
                track.album,
                track.artist || undefined,
                track.source_type || undefined,
                track.cover_url || undefined,
            );
        }
    }

    function handleDiscoverTrackGoToArtist(artistName: string) {
        openArtist(undefined, artistName);
    }

    async function fetchDiscoverAlbumTracks(album: Album): Promise<Track[]> {
        const meta = discoverAlbumMeta.get(album.id);
        if (!meta) return [];
        if (meta.tracks && meta.tracks.length > 0) {
            return meta.tracks.map((t) =>
                toAudionTrack(t, meta.title, meta.cover_url, meta.artist),
            );
        }
        const detail = await globalProviders.getAlbum(
            meta.id,
            meta.provider_id,
        );
        if (!detail?.tracks?.length) return [];
        return detail.tracks.map((t: MetadataTrackItem) =>
            toAudionTrack(t, detail.title, detail.cover_url, detail.artist),
        );
    }

    async function fetchDiscoverArtistTracks(artist: Artist): Promise<Track[]> {
        return (await songsBy(artist.name)).songs.map(songTrack);
    }

    function handleDiscoverAlbumClick(album: Album) {
        const meta = discoverAlbumMeta.get(album.id);
        if (!meta) return;
        navigateToAlbum(
            meta.id,
            meta.title,
            meta.artist,
            meta.provider_id,
            meta.cover_url,
        );
    }

    async function handleDiscoverAlbumPlay(album: Album) {
        const meta = discoverAlbumMeta.get(album.id);
        if (!meta) return;
        try {
            const tracks = await fetchDiscoverAlbumTracks(album);
            if (tracks.length > 0) {
                playTracks(tracks, 0, {
                    type: "album",
                    displayName: meta.title,
                });
            } else {
                handleDiscoverAlbumClick(album);
            }
        } catch {
            handleDiscoverAlbumClick(album);
        }
    }

    function handleDiscoverAlbumContextMenu(album: Album, e: MouseEvent) {
        contextMenu.set({
            visible: true,
            x: e.clientX,
            y: e.clientY,
            items: buildAlbumContextMenu({
                album,
                showPlay: true,
                showAddToQueue: true,
                showGoToArtist: !!album.artist,
                showPin: false,
                showChangeArtwork: false,
                showDelete: false,
                getTracks: fetchDiscoverAlbumTracks,
                onPlay: handleDiscoverAlbumPlay,
                onGoToArtist: (artistName) => {
                    openArtist(undefined, artistName);
                },
                t: $_,
            }),
        });
    }

    function handleDiscoverArtistClick(artist: Artist) {
        openArtist(discoverArtistMeta.get(artist.name), artist.name);
    }

    async function handleDiscoverArtistPlay(artist: Artist) {
        const meta = discoverArtistMeta.get(artist.name);
        if (!meta) return;
        try {
            const tracks = await fetchDiscoverArtistTracks(artist);
            if (tracks.length > 0) {
                playTracks(tracks, 0, {
                    type: "artist",
                    artistName: meta.name,
                    displayName: meta.name,
                });
            } else {
                handleDiscoverArtistClick(artist);
            }
        } catch {
            handleDiscoverArtistClick(artist);
        }
    }

    function handleDiscoverArtistContextMenu(artist: Artist, e: MouseEvent) {
        contextMenu.set({
            visible: true,
            x: e.clientX,
            y: e.clientY,
            items: buildArtistContextMenu({
                artist,
                showPlay: true,
                showAddToQueue: true,
                showPin: false,
                showChangeArtwork: false,
                getTracks: fetchDiscoverArtistTracks,
                onPlay: handleDiscoverArtistPlay,
                t: $_,
            }),
        });
    }

    async function playSong(
        track: MetadataTrackItem,
        contextTracks?: MetadataTrackItem[],
        fallbackAlbum?: string,
        fallbackCover?: string,
    ) {
        loadingStreamId = track.id || track.external_id || track.title;
        try {
            // Check if track is a MusicBrainz recording without external stream provider
            if (
                (track.source_type === "musicbrainz" ||
                    track.provider_id === "musicbrainz") &&
                activeStreamProviders.length === 0
            ) {
                await playViaListenBrainz(track);
                return;
            }

            const queue =
                contextTracks && contextTracks.length > 0
                    ? contextTracks.map((t) =>
                          toAudionTrack(t, fallbackAlbum, fallbackCover),
                      )
                    : [toAudionTrack(track, fallbackAlbum, fallbackCover)];

            const startIdx = Math.max(
                0,
                queue.findIndex(
                    (t) =>
                        t.external_id === (track.external_id || track.id) ||
                        t.title === track.title,
                ),
            );

            playTracks(queue, startIdx >= 0 ? startIdx : 0);
        } catch (e) {
            console.error("[Discover] playSong failed:", e);
            addToast($_("discover.metadataLookupFailed"), "error");
        } finally {
            loadingStreamId = null;
        }
    }

    async function playViaListenBrainz(track: MetadataTrackItem) {
        try {
            const token = await getListenbrainzToken();
            const headers: Record<string, string> = {
                Accept: "application/json",
            };
            if (token) headers["Authorization"] = `Token ${token}`;

            const mbid = track.external_id || track.id;
            const query = new URLSearchParams({
                recording_mbids: mbid,
                artist_name: track.artist,
                recording_name: track.title,
                inc: "metadata",
            });

            const resp = await fetch(
                `https://api.listenbrainz.org/1/metadata/lookup/?${query.toString()}`,
                { headers },
            );
            const data = await resp.json();
            const meta = data[mbid];

            let streamUrl = null;
            let sourceType = "external";

            if (meta) {
                const recRels = !Array.isArray(meta.recording?.rels)
                    ? meta.recording?.rels || {}
                    : {};
                const artistRels = !Array.isArray(
                    meta.artist?.artists?.[0]?.rels,
                )
                    ? meta.artist?.artists?.[0]?.rels || {}
                    : {};

                streamUrl =
                    recRels["free streaming"] ||
                    recRels["streaming"] ||
                    artistRels["free streaming"] ||
                    artistRels["streaming"];
            }

            if (!streamUrl) {
                addToast($_("discover.noStreamUrl"), "error");
                return;
            }

            if (streamUrl.includes("tidal.com")) sourceType = "tidal";
            else if (streamUrl.includes("spotify.com")) sourceType = "spotify";
            else if (
                streamUrl.includes("youtube.com") ||
                streamUrl.includes("youtu.be")
            )
                sourceType = "youtube";

            const audionTrack: Track = {
                id: -1,
                path: `plugin://${sourceType}`,
                title: track.title,
                artist: track.artist,
                album: track.album || "Unknown Album",
                track_number: track.track_number ?? 1,
                duration: track.duration || 0,
                album_id: null,
                format: "STREAM",
                bitrate: 0,
                source_type: sourceType,
                external_id: streamUrl,
                cover_url: track.cover_url || null,
                disc_number: track.disc_number ?? 1,
            };
            playTracks([audionTrack], 0);
        } catch (e) {
            console.error("[Discover] ListenBrainz playback error:", e);
            addToast($_("discover.metadataLookupFailed"), "error");
        }
    }

    // The album this page was opened on, when it was.
    const opened = $currentView.type === "discover" ? $currentView.album : undefined;

    let contentEl: HTMLElement;

    onDestroy(() => {
        if (searchTimer) clearTimeout(searchTimer);
        // A page opened on an album leaves the search kept from before as it is.
        if (navStack[0]?.type !== "search") return;
        kept = {
            searchInput, lastQuery, activeTab, selectedProviderId, trackResults, albumResults, artistResults, navStack,
            searchState, top: contentEl?.scrollTop ?? 0,
        };
    });

    onMount(() => {
        const stopWatching = watchRequests();
        if (opened) {
            navStack = [];
            navigateToAlbum(opened.id, opened.title, opened.artist, "auralis", opened.cover_url);
        } else if ($currentView.type === "discover" && $currentView.query) {
            searchInput = $currentView.query;
            activeTab = "all";
            executeSearch();
        } else if (kept?.searchInput) {
            const { top } = kept;
            ({ searchInput, lastQuery, activeTab, selectedProviderId, trackResults, albumResults, artistResults, navStack, searchState } = kept as any);
            searchQuery.set(searchInput.trim());
            const last = navStack[navStack.length - 1];
            if (last.type === "album") loadAlbum(last);

            if (searchState === "loading") executeSearch(true);
            requestAnimationFrame(() => requestAnimationFrame(() => contentEl?.scrollTo(0, top)));
        }
        const unregisterBack = registerBackHandler(() => {
            if (navStack.length > 1) {
                popNav();
                return true;
            }
            return false;
        });
        return () => {
            stopWatching();
            unregisterBack();
        };
    });
</script>

<div class="discover-root">
    <!-- Header -->
    <header class="discover-header">
        <div class="header-row">
            <div class="header-title-group">
                <div>
                    <h1>{$_("sidebar.discover")}</h1>
                    <p class="header-subtitle">
                        {$_("auralis.discoverHint")}
                    </p>
                </div>
            </div>

            <!-- Provider Connection Status Bar -->
            {#if !$isMobile || currentNav.type === "search"}
            <div class="provider-status-bar">
                <div class="provider-badge stream-status">
                    {#if activeStreamProviders.length > 0}
                        <span class="status-dot online"></span>
                        <span class="provider-text">
                            {$_("discover.streamingVia")}:
                            <strong>{activeStreamProviders[0].name}</strong>
                            {#if activeStreamProviders.length > 1}
                                <span class="provider-extra"
                                    >+{activeStreamProviders.length - 1}</span
                                >
                            {/if}
                        </span>
                    {:else}
                        <span class="status-dot offline"></span>
                        <span class="provider-text warning">
                            {$_("discover.noStreamProvider")}
                        </span>
                    {/if}
                </div>
            </div>
            {/if}
        </div>

        <!-- Search Bar with Provider Selector -->
        <div class="search-composite">
            <div class="search-bar">
                <Icon name="search" size={20} className="search-icon" />
                <input
                    type="text"
                    class="search-input"
                    placeholder={$_("auralis.discoverPlaceholder")}
                    bind:value={searchInput}
                    on:input={debounceSearch}
                    on:keydown={handleKeydown}
                />
                {#if searchInput}
                    <button
                        class="clear-btn"
                        aria-label="Clear search"
                        on:click={resetSearch}
                    >
                        <Icon name="x" size={18} />
                    </button>
                {/if}
            </div>

            <!-- Metadata Provider Filter Dropdown -->
            <div class="provider-select-wrapper">
                <Icon name="server" size={16} className="select-icon" />
                <select
                    class="provider-select"
                    value={selectedProviderId}
                    on:change={handleProviderChange}
                    aria-label={$_("discover.provider")}
                >
                    <option value="all">{$_("discover.allProviders")}</option
                    >
                    {#each activeMetadataProviders as mp}
                        <option value={mp.id}>{mp.name}</option>
                    {/each}
                </select>
            </div>
        </div>

        <!-- Tabs & Breadcrumbs Bar -->
        {#if currentNav.type === "search"}
            <div class="tab-bar">
                <button
                    class="tab"
                    class:active={activeTab === "all"}
                    on:click={() => switchTab("all")}
                >
                    <Icon name="grid" size={16} />
                    {$_("discover.tabAll")}
                </button>
                <button
                    class="tab"
                    class:active={activeTab === "tracks"}
                    on:click={() => switchTab("tracks")}
                >
                    <Icon name="music" size={16} />
                    {$_("discover.tabSongs")}
                    {#if trackResults.length + (ownFound?.songs.length ?? 0) > 0}
                        <span class="tab-badge">{trackResults.length + (ownFound?.songs.length ?? 0)}</span>
                    {/if}
                </button>
                <button
                    class="tab"
                    class:active={activeTab === "albums"}
                    on:click={() => switchTab("albums")}
                >
                    <Icon name="disc" size={16} />
                    {$_("discover.tabReleases")}
                    {#if albumResults.length + (ownFound?.albums.length ?? 0) > 0}
                        <span class="tab-badge">{albumResults.length + (ownFound?.albums.length ?? 0)}</span>
                    {/if}
                </button>
                <button
                    class="tab"
                    class:active={activeTab === "artists"}
                    on:click={() => switchTab("artists")}
                >
                    <Icon name="users" size={16} />
                    {$_("discover.tabArtists")}
                    {#if shownArtists.length > 0}
                        <span class="tab-badge">{shownArtists.length}</span>
                    {/if}
                </button>
                {#if withAuralis}
                    <button
                        class="tab"
                        class:active={activeTab === "books"}
                        on:click={() => switchTab("books")}
                    >
                        <Icon name="headphones" size={16} />
                        {$_("auralis.audiobooks")}
                        {#if ownFound?.books.length}
                            <span class="tab-badge">{ownFound.books.length}</span>
                        {/if}
                    </button>
                    <button
                        class="tab"
                        class:active={activeTab === "podcasts"}
                        on:click={() => switchTab("podcasts")}
                    >
                        <Icon name="mic-2" size={16} />
                        {$_("auralis.podcasts")}
                        {#if ownFound?.podcasts.length}
                            <span class="tab-badge">{ownFound.podcasts.length}</span>
                        {/if}
                    </button>
                {/if}
            </div>
        {:else}
            <!-- Breadcrumb Navigation Bar -->
            <div class="breadcrumb-bar" in:fade={{ duration: 150 }}>
                <button
                    class="back-nav-btn"
                    on:click={() => (navStack.length > 1 ? popNav() : goBack())}
                    title={$_("discover.back")}
                >
                    <Icon name="arrow-left" size={18} />
                    <span>{$_("discover.back")}</span>
                </button>
                <div class="breadcrumb-trail">
                    {#each navStack as item, idx}
                        {#if idx > 0}
                            <span class="breadcrumb-sep">/</span>
                        {/if}
                        <button
                            class="breadcrumb-item"
                            class:active={idx === navStack.length - 1}
                            on:click={() => goToBreadcrumb(idx)}
                        >
                            {#if item.type === "search"}
                                {$_("sidebar.discover")}
                            {:else if item.type === "album"}
                                <Icon name="disc" size={14} />
                                <span>{item.title || "Album"}</span>
                            {/if}
                        </button>
                    {/each}
                </div>
            </div>
        {/if}
    </header>

    <!-- Content Area -->
    <div class="discover-content" bind:this={contentEl}>
        <!-- 1. SEARCH RESULTS VIEW -->
        {#if currentNav.type === "search"}
            {#if searchState === "idle" && !searchInput.trim()}
                {#if !$session.signed_in}
                    <div class="empty-state" in:fade={{ duration: 200 }}>
                        <Icon name="compass" size={64} />
                        <p>{$_("auralis.signInTitle")}</p>
                        <span class="hint">{$_("auralis.discoverSignInHint")}</span>
                        <button type="button" class="discover-action-btn" on:click={startSignIn}>{$_("auralis.signIn")}</button>
                    </div>
                {:else if $resolvedSearchHistory.length === 0}
                    <div class="empty-state" in:fade={{ duration: 200 }}>
                        <Icon name="compass" size={64} />
                        <p>{$_("auralis.discoverTitle")}</p>
                        <span class="hint">{$_("auralis.discoverHint")}</span>
                    </div>
                {/if}
                {#if $resolvedSearchHistory.length > 0}
                    <section class="section-block" in:fade={{ duration: 200 }}>
                        <div class="section-header">
                            <h2>{$_("auralis.recentSearches")}</h2>
                            <button class="view-all-link" on:click={clearHistory}>{$_("auralis.clear")}</button>
                        </div>
                        {#each $resolvedSearchHistory as entry (entry.index)}
                            <div class="recent-row">
                                <button type="button" class="recent-main" on:click={() => pickHistory(entry)}>
                                    <span class="recent-art">
                                        {#if entry.art}<img src={entry.art} alt="" loading="lazy" />{:else}<Icon name={entry.type === "query" ? "clock" : "music"} size={18} />{/if}
                                    </span>
                                    <span class="recent-text">
                                        <span class="truncate">{entry.label}</span>
                                        {#if entry.subLabel}<small class="truncate">{entry.subLabel}</small>{/if}
                                    </span>
                                </button>
                                <button type="button" class="recent-remove" aria-label="{$_('common.remove', { default: 'Remove' })} {entry.label}" on:click={() => removeHistoryItem(entry.index)}>
                                    <Icon name="x" size={18} />
                                </button>
                            </div>
                        {/each}
                    </section>
                {/if}
            {:else if searchState === "error"}
                <div class="error-state" in:fade={{ duration: 200 }}>
                    <Icon name="alert-circle" size={48} />
                    <p>{$_("discover.searchFailedTitle")}</p>
                    <span class="hint">{errorMsg}</span>
                    <button type="button" class="discover-action-btn" on:click={() => executeSearch()}>
                        {$_("common.retry", { default: "Retry" })}
                    </button>
                </div>
            {:else}
                {#if ownMusic || ownSpoken.length > 0}
                    <section class="section-block">
                        <div class="section-header"><h2>{$_("auralis.inYourLibrary")}</h2></div>
                        {#if ownSpoken.length > 0}
                            <div class="own-rows">
                                {#each activeTab === "all" ? ownSpoken.slice(0, TOP) : ownSpoken as r (refKey(r.ref))}
                                    <ItemRow
                                        art={r.art}
                                        kind={r.kind}
                                        title={r.title}
                                        meta={[r.youtube ? "YouTube" : $_(`auralis.${r.kind === "book" ? "audiobook" : r.kind === "show" ? "podcast" : "episode"}`), r.creators.join(", "), r.parent?.title].filter(Boolean).join(" • ")}
                                        now={$playingKey === refKey(r.ref)}
                                        menu={() => itemMenu({ ref: r.ref, kind: r.kind as "book", show: r.kind === "episode" ? r.parent?.ref : null }, $_)}
                                        on:open={() => openSpoken(r)}
                                    />
                                {/each}
                            </div>
                        {/if}
                        {#if ownMusic}
                            <div class="own-music">
                                <SearchResults compact={activeTab === "all"} sectionOrder={LIBRARY_SECTIONS} hiddenSections={new Set(HIDDEN[activeTab])} />
                            </div>
                        {/if}
                    </section>
                {/if}
                {#if $foundError && withAuralis}
                    <div class="error-state" role="alert">
                        <p>{$_("discover.searchFailedTitle")}</p>
                        <span class="hint">{$foundError}</span>
                        <button type="button" class="discover-action-btn" on:click={() => executeSearch()}>{$_("auralis.tryAgain")}</button>
                    </div>
                {/if}
                {#if ownFound?.streaming === "unavailable" && ["all", "tracks"].includes(activeTab)}
                    <p class="hint">{$_("auralis.streamingUnavailable")}</p>
                {/if}
                {#if ownFound?.youtubeResting && ["all", "podcasts"].includes(activeTab)}
                    <p class="hint">{$_("auralis.youtubeResting")}</p>
                {/if}
                {#if nothingFound}
                    <div class="no-results">
                        <p>{$_("main.noResultsFound")}</p>
                        {#if !$session.signed_in}
                            <span class="hint">{$_("auralis.discoverSignInHint")}</span>
                            <button type="button" class="discover-action-btn" on:click={startSignIn}>{$_("auralis.signIn")}</button>
                        {/if}
                    </div>
                {:else}
                    <!-- OVERVIEW (ALL) TAB -->
                    {#if activeTab === "all"}
                        <!-- SONGS SECTION -->
                        {#if waiting.has("songs")}
                            <Finding title={$_("discover.tabSongs")} />
                        {/if}
                        {#if ownFound?.songs.length}
                            <section class="section-block">
                                <div class="section-header">
                                    <h2>{$_("discover.tabSongs")}</h2>
                                    {#if ownFound.songs.length > TOP}
                                        <button class="view-all-link" on:click={() => switchTab("tracks")}>
                                            {$_("discover.showAllCount", { values: { count: ownFound.songs.length } })}
                                            <Icon name="arrow-right" size={14} />
                                        </button>
                                    {/if}
                                </div>
                                <SongRows songs={ownFound?.songs ?? []} limit={TOP} />
                            </section>
                        {/if}
                        {#if trackResults.length > 0}
                            <section class="section-block">
                                <div class="section-header">
                                    <h2>{$_("discover.tabSongs")}</h2>
                                    <button
                                        class="view-all-link"
                                        on:click={() => switchTab("tracks")}
                                    >
                                        {$_("discover.showAllCount", {
                                            values: {
                                                count: trackResults.length,
                                            },
                                        })}
                                        <Icon name="arrow-right" size={14} />
                                    </button>
                                </div>
                                <TrackList
                                    tracks={nativeSearchTopTracks}
                                    queueTracks={nativeSearchTracks}
                                    externalScroll={true}
                                    showToolbar={false}
                                    onPlayTrack={handleDiscoverTrackPlay}
                                    onGoToAlbum={handleDiscoverTrackGoToAlbum}
                                    onGoToArtist={handleDiscoverTrackGoToArtist}
                                />
                            </section>
                        {/if}

                        <!-- ALBUMS SECTION -->
                        {#if waiting.has("albums")}
                            <Finding title={$_("discover.tabReleases")} />
                        {/if}
                        {#if ownFound?.albums.length}
                            <section class="section-block">
                                <div class="section-header">
                                    <h2>{$_("discover.tabReleases")}</h2>
                                    {#if ownFound.albums.length > TOP}
                                        <button class="view-all-link" on:click={() => switchTab("albums")}>
                                            {$_("discover.showAllCount", { values: { count: ownFound.albums.length } })}
                                            <Icon name="arrow-right" size={14} />
                                        </button>
                                    {/if}
                                </div>
                                <OutsideRows which="albums" found={ownFound} limit={TOP} on:album={(e) => openRequestable(e.detail)} />
                            </section>
                        {/if}
                        {#if albumResults.length > 0}
                            <section class="section-block">
                                <div class="section-header">
                                    <h2>{$_("discover.tabReleases")}</h2>
                                    <button
                                        class="view-all-link"
                                        on:click={() => switchTab("albums")}
                                    >
                                        {$_("discover.showAllCount", {
                                            values: {
                                                count: albumResults.length,
                                            },
                                        })}
                                        <Icon name="arrow-right" size={14} />
                                    </button>
                                </div>
                                <AlbumGrid
                                    albums={nativeSearchTopAlbums}
                                    externalScroll={true}
                                    disableLoadMore={true}
                                    disablePinSorting={true}
                                    getCoverUrl={(a) => discoverAlbumMeta.get(a.id)?.cover_url || null}
                                    onAlbumClick={(a) => handleDiscoverAlbumClick(a)}
                                    onAlbumPlay={(a) => handleDiscoverAlbumPlay(a)}
                                    onAlbumContextMenu={(a, e) => handleDiscoverAlbumContextMenu(a, e)}
                                    onArtistClick={(name) => openArtist(undefined, name)}
                                />
                            </section>
                        {/if}

                        {#if waiting.has("books")}
                            <Finding title={$_("auralis.audiobooks")} />
                        {/if}
                        {#if ownFound?.books.length}
                            <section class="section-block">
                                <div class="section-header">
                                    <h2>{$_("auralis.audiobooks")}</h2>
                                    {#if ownFound.books.length > TOP}
                                        <button class="view-all-link" on:click={() => switchTab("books")}>
                                            {$_("discover.showAllCount", { values: { count: ownFound.books.length } })}
                                            <Icon name="arrow-right" size={14} />
                                        </button>
                                    {/if}
                                </div>
                                <OutsideRows which="books" found={ownFound} limit={TOP} />
                            </section>
                        {/if}
                        {#if waiting.has("podcasts")}
                            <Finding title={$_("auralis.podcasts")} />
                        {/if}
                        {#if ownFound?.podcasts.length}
                            <section class="section-block">
                                <div class="section-header">
                                    <h2>{$_("auralis.podcasts")}</h2>
                                    {#if ownFound.podcasts.length > TOP}
                                        <button class="view-all-link" on:click={() => switchTab("podcasts")}>
                                            {$_("discover.showAllCount", { values: { count: ownFound.podcasts.length } })}
                                            <Icon name="arrow-right" size={14} />
                                        </button>
                                    {/if}
                                </div>
                                <OutsideRows which="podcasts" found={ownFound} limit={TOP} />
                            </section>
                        {/if}

                        <!-- ARTISTS SECTION -->
                        {#if waiting.has("artists")}
                            <Finding title={$_("discover.tabArtists")} />
                        {/if}
                        {#if shownArtists.length > 0}
                            <section class="section-block">
                                <div class="section-header">
                                    <h2>{$_("discover.tabArtists")}</h2>
                                    <button
                                        class="view-all-link"
                                        on:click={() => switchTab("artists")}
                                    >
                                        {$_("discover.showAllCount", {
                                            values: {
                                                count: shownArtists.length,
                                            },
                                        })}
                                        <Icon name="arrow-right" size={14} />
                                    </button>
                                </div>
                                <ArtistGrid
                                    artists={nativeSearchTopArtists}
                                    externalScroll={true}
                                    disablePinSorting={true}
                                    getPictureUrl={(a) => discoverArtistMeta.get(a.name)?.avatar_url || null}
                                    getSecondaryText={(a) => {
                                        const meta = discoverArtistMeta.get(a.name);
                                        return meta?.disambiguation || meta?.country || "";
                                    }}
                                    onArtistClick={(a) => handleDiscoverArtistClick(a)}
                                    onArtistPlay={(a) => handleDiscoverArtistPlay(a)}
                                    onArtistContextMenu={(a, e) => handleDiscoverArtistContextMenu(a, e)}
                                />
                            </section>
                        {/if}

                        <!-- SONGS ONLY TAB -->
                    {:else if activeTab === "tracks"}
                        <SongRows songs={ownFound?.songs ?? []} />
                        {#if trackResults.length > 0}
                            <TrackList
                                tracks={nativeSearchTracks}
                                externalScroll={true}
                                onPlayTrack={handleDiscoverTrackPlay}
                                onGoToAlbum={handleDiscoverTrackGoToAlbum}
                                onGoToArtist={handleDiscoverTrackGoToArtist}
                            />
                        {/if}

                        <!-- ALBUMS ONLY TAB -->
                    {:else if activeTab === "albums"}
                        <OutsideRows which="albums" found={ownFound} on:album={(e) => openRequestable(e.detail)} />
                        {#if albumResults.length > 0}
                            <AlbumGrid
                                albums={nativeSearchAlbums}
                                externalScroll={true}
                                disableLoadMore={true}
                                disablePinSorting={true}
                                getCoverUrl={(a) => discoverAlbumMeta.get(a.id)?.cover_url || null}
                                onAlbumClick={(a) => handleDiscoverAlbumClick(a)}
                                onAlbumPlay={(a) => handleDiscoverAlbumPlay(a)}
                                onAlbumContextMenu={(a, e) => handleDiscoverAlbumContextMenu(a, e)}
                                onArtistClick={(name) => openArtist(undefined, name)}
                            />
                        {/if}

                        <!-- ARTISTS ONLY TAB -->
                    {:else if activeTab === "artists"}
                        {#if shownArtists.length > 0}
                            <ArtistGrid
                                artists={nativeSearchArtists}
                                externalScroll={true}
                                disablePinSorting={true}
                                getPictureUrl={(a) => discoverArtistMeta.get(a.name)?.avatar_url || null}
                                getSecondaryText={(a) => {
                                    const meta = discoverArtistMeta.get(a.name);
                                    return meta?.disambiguation || meta?.country || "";
                                }}
                                onArtistClick={(a) => handleDiscoverArtistClick(a)}
                                onArtistPlay={(a) => handleDiscoverArtistPlay(a)}
                                onArtistContextMenu={(a, e) => handleDiscoverArtistContextMenu(a, e)}
                            />
                        {/if}
                    {:else if activeTab === "books"}
                        <OutsideRows which="books" found={ownFound} />
                    {:else if activeTab === "podcasts"}
                        <OutsideRows which="podcasts" found={ownFound} />
                    {/if}
                {/if}
                {#if findingMore}
                    <div class="loading-state" class:more={ownMusic || ownSpoken.length > 0 || !!ownFound}>
                        <div class="spinner"></div>
                        <p>{$_("discover.searching")}</p>
                    </div>
                {/if}
            {/if}

            <!-- 2. ALBUM DETAIL VIEW (Song > Album > Artist) -->
        {:else if currentNav.type === "album"}
            <div class="detail-page" in:fade={{ duration: 180 }}>
                {#if albumLoading}
                    <div class="loading-state">
                        <div class="spinner"></div>
                        <p>{$_("discover.fetchingTracklist")}</p>
                    </div>
                {:else if currentAlbumDetail}
                    <!-- Album Header Banner -->
                    <div class="hero-header album-hero">
                        <div class="hero-cover album-cover-lg">
                            {#if currentAlbumDetail.cover_url}
                                <img
                                    src={currentAlbumDetail.cover_url}
                                    alt={currentAlbumDetail.title}
                                    on:load={(e) => ((e.currentTarget as HTMLElement).style.visibility = "")}
                                    on:error={(e) => ((e.currentTarget as HTMLElement).style.visibility = "hidden")}
                                />
                            {:else}
                                <div class="cover-fallback">
                                    <Icon name="disc" size={64} />
                                </div>
                            {/if}
                        </div>
                        <div class="hero-info">
                            <span class="hero-eyebrow">
                                {currentAlbumDetail.release_type || "ALBUM"}
                                {#if findLocalAlbumId(currentAlbumDetail.title) !== undefined}
                                    <span class="library-badge">
                                        <Icon name="check" size={12} />
                                        {$_("discover.inLibrary")}
                                    </span>
                                {/if}
                            </span>
                            <h1 class="hero-title">
                                {currentAlbumDetail.title}
                            </h1>
                            <div class="hero-meta-line">
                                <button
                                    class="artist-pill-btn"
                                    on:click={() =>
                                        openArtist(
                                            { id: currentAlbumDetail?.artist_id, provider_id: currentAlbumDetail?.provider_id },
                                            currentAlbumDetail?.artist,
                                        )}
                                >
                                    <Icon name="user" size={14} />
                                    <span>{currentAlbumDetail.artist}</span>
                                    <Icon name="chevron-right" size={14} />
                                </button>
                                {#if currentAlbumDetail.year}
                                    <span class="meta-dot">•</span>
                                    <span>{currentAlbumDetail.year}</span>
                                {/if}
                                {#if currentAlbumDetail.tracks && currentAlbumDetail.tracks.length > 0}
                                    <span class="meta-dot">•</span>
                                    <span
                                        >{currentAlbumDetail.tracks
                                            .length} songs</span
                                    >
                                {/if}
                            </div>

                            <!-- Actions -->
                            <div class="hero-actions">
                                {#if albumRequest}
                                    <span class="request-state" class:failed={albumRequest.status === "failed"} role="status">
                                        {statusWords(albumRequest.status, albumRequest.progress, albumRequest.reason)}
                                    </span>
                                {/if}
                                {#if albumRequest?.status === "needsChoice"}
                                    <button class="btn-primary" on:click={goToRequests}>{$_("auralis.choose")}</button>
                                {:else if albumRef && !albumOwned && (!albumRequest || albumRequest.status === "failed")}
                                    <button class="btn-secondary" on:click={requestAlbum} disabled={asking}>
                                        <Icon name="download" size={18} />
                                        {$_(albumRequest ? "auralis.tryAgain" : "auralis.request")}
                                    </button>
                                {/if}
                                {#if currentAlbumDetail.tracks && currentAlbumDetail.tracks.length > 0}
                                    <button
                                        class="btn-primary"
                                        on:click={() =>
                                            currentAlbumDetail?.tracks &&
                                            playSong(
                                                currentAlbumDetail.tracks[0],
                                                currentAlbumDetail.tracks,
                                                currentAlbumDetail.title,
                                                currentAlbumDetail.cover_url,
                                            )}
                                    >
                                        <Icon name="play" size={18} />
                                        {$_("discover.playAll")}
                                    </button>
                                    {#if !$session.signed_in}
                                    <button
                                        class="btn-secondary"
                                        on:click={() =>
                                            currentAlbumDetail &&
                                            saveAlbumToLibrary(currentAlbumDetail)}
                                        disabled={isSavingAlbum}
                                        title={isCurrentAlbumSaved ? "Album saved in library" : "Save all tracks in album to library"}
                                    >
                                        {#if isSavingAlbum}
                                            <div class="spinner-tiny"></div>
                                            <span>Saving album...</span>
                                        {:else if isCurrentAlbumSaved}
                                            <Icon name="heart-filled" size={16} />
                                            <span>In library</span>
                                        {:else}
                                            <Icon name="heart" size={16} />
                                            <span>Save Album</span>
                                        {/if}
                                    </button>
                                    {/if}
                                {/if}
                                {#if findLocalAlbumId(currentAlbumDetail.title) !== undefined}
                                    <button
                                        class="btn-secondary"
                                        on:click={() => {
                                            const id = findLocalAlbumId(
                                                currentAlbumDetail?.title,
                                            );
                                            if (id !== undefined)
                                                goToAlbumDetail(id);
                                        }}
                                    >
                                        <Icon name="library" size={16} />
                                        {$_("main.goToAlbum")}
                                    </button>
                                {/if}
                            </div>
                        </div>
                    </div>

                    <!-- Album Tracklist -->
                    <div class="detail-tracklist-section">
                        <h3>{$_("common.tracks")}</h3>
                        {#if currentAlbumDetail.tracks && currentAlbumDetail.tracks.length > 0}
                            <TrackList
                                tracks={nativeAlbumTracks}
                                externalScroll={true}
                                showAlbum={false}
                                playbackContext={{ type: "album", displayName: currentAlbumDetail.title }}
                                onPlayTrack={handleDiscoverTrackPlay}
                                onGoToAlbum={handleDiscoverTrackGoToAlbum}
                                onGoToArtist={handleDiscoverTrackGoToArtist}
                            />
                        {:else}
                            <p class="hint">
                                {$_("discover.noTracksForRelease")}
                            </p>
                        {/if}
                    </div>
                {/if}
            </div>

            <!-- 3. ARTIST DETAIL VIEW (Song > Album > Artist) -->
        {/if}
    </div>
</div>

<style>
    .own-rows {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-xs);
    }

    .own-music :global(.search-results.search-results) {
        padding: 0;
    }

    .own-music :global(section:last-child) {
        margin-bottom: 0;
    }

    .loading-state.more {
        min-height: 0;
        padding: var(--spacing-md) 0;
    }

    .request-state {
        color: var(--accent-primary);
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
    }

    .request-state.failed {
        color: var(--error-color);
    }

    .recent-row {
        display: flex;
        align-items: center;
        border-radius: var(--radius-sm);
    }

    .recent-row:hover {
        background: var(--bg-elevated);
    }

    .recent-main {
        display: flex;
        flex: 1;
        align-items: center;
        gap: var(--spacing-md);
        min-width: 0;
        min-height: 52px;
        padding: var(--spacing-xs) var(--spacing-sm);
        border: none;
        background: none;
        color: var(--text-primary);
        text-align: left;
        cursor: pointer;
    }

    .recent-art {
        display: flex;
        align-items: center;
        justify-content: center;
        flex-shrink: 0;
        width: 40px;
        height: 40px;
        overflow: hidden;
        border-radius: var(--radius-xs);
        background: var(--bg-surface);
        color: var(--text-subdued);
    }

    .recent-art img {
        width: 100%;
        height: 100%;
        object-fit: cover;
    }

    .recent-text {
        display: flex;
        flex-direction: column;
        gap: 2px;
        min-width: 0;
        font-size: 0.9375rem;
    }

    .recent-text small {
        color: var(--text-secondary);
        font-size: var(--font-size-sm);
    }

    .truncate {
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .recent-remove {
        display: flex;
        align-items: center;
        justify-content: center;
        flex-shrink: 0;
        width: 44px;
        height: 44px;
        border: none;
        background: none;
        color: var(--text-subdued);
        cursor: pointer;
    }

    /* ── Root Layout ── */
    .discover-root {
        display: flex;
        flex-direction: column;
        height: 100%;
        max-width: 100%;
        overflow: hidden;
        position: relative;
        background: transparent;
    }

    .discover-header {
        flex-shrink: 0;
        padding: var(--spacing-lg) var(--spacing-xl) var(--spacing-sm);
        background: transparent;
    }

    .header-row {
        display: flex;
        align-items: center;
        justify-content: space-between;
        margin-bottom: var(--spacing-md);
        gap: 16px;
    }

    .header-title-group {
        display: flex;
        align-items: center;
        gap: 14px;
    }

    .discover-header h1 {
        font-size: var(--font-size-3xl);
        font-weight: var(--font-weight-bold);
        letter-spacing: -0.01em;
        margin: 0;
        color: var(--text-primary);
    }

    .header-subtitle {
        font-size: var(--font-size-sm);
        color: var(--text-secondary);
        margin: 2px 0 0;
    }

    /* ── Provider Status Bar ── */
    .provider-status-bar {
        display: flex;
        align-items: center;
        gap: 10px;
    }

    .provider-badge {
        display: inline-flex;
        align-items: center;
        gap: 8px;
        padding: 6px 12px;
        border-radius: var(--radius-full);
        background: var(--bg-elevated);
        border: 1px solid var(--border-color);
        font-size: var(--font-size-xs);
        color: var(--text-secondary);
    }

    .status-dot {
        width: 8px;
        height: 8px;
        border-radius: 50%;
        flex-shrink: 0;
    }

    .status-dot.online {
        background: var(--accent-primary);
    }

    .status-dot.offline {
        background: var(--accent-warning);
    }

    .provider-extra {
        color: var(--accent-primary);
        font-weight: bold;
        margin-left: 2px;
    }

    .provider-text.warning {
        color: var(--text-subdued);
    }

    /* ── Search Composite ── */
    .search-composite {
        display: flex;
        gap: 12px;
        align-items: center;
        margin-bottom: var(--spacing-md);
    }

    .search-bar {
        flex: 1;
        display: flex;
        align-items: center;
        gap: 10px;
        background: var(--bg-elevated);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        min-height: 42px;
        padding: 0 14px;
        transition: border-color var(--transition-fast), box-shadow var(--transition-fast);
    }

    .search-bar:focus-within {
        border-color: var(--accent-primary);
        box-shadow: 0 0 0 2px var(--accent-subtle);
    }

    .search-input {
        flex: 1;
        min-width: 0;
        background: none;
        border: none;
        color: var(--text-primary);
        font-size: var(--font-size-md);
        outline: none;
    }

    .search-input::placeholder {
        color: var(--text-subdued);
    }

    .clear-btn {
        background: none;
        border: none;
        color: var(--text-secondary);
        cursor: pointer;
        padding: 2px;
        display: flex;
        align-items: center;
        justify-content: center;
        flex-shrink: 0;
        border-radius: var(--radius-full);
    }

    .clear-btn:hover {
        color: var(--text-primary);
    }

    .provider-select-wrapper {
        position: relative;
        display: flex;
        align-items: center;
        background: var(--bg-elevated);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        min-height: 42px;
        padding: 0 12px;
    }

    .provider-select-wrapper:focus-within {
        border-color: var(--accent-primary);
        box-shadow: 0 0 0 2px var(--accent-subtle);
    }

    .provider-select {
        background: transparent;
        border: none;
        color: var(--text-primary);
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-medium);
        padding: 10px 6px;
        cursor: pointer;
        outline: none;
    }

    .provider-select option {
        background: var(--bg-elevated);
        color: var(--text-primary);
    }

    /* ── Tab Bar ── */
    .tab-bar {
        display: flex;
        gap: var(--spacing-xs);
        border-top: 1px solid transparent;
    }

    .tab {
        display: flex;
        align-items: center;
        gap: 6px;
        min-height: 42px;
        padding: 8px var(--spacing-md) 10px;
        background: none;
        border: none;
        border-bottom: 2px solid transparent;
        color: var(--text-secondary);
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-medium);
        cursor: pointer;
        transition:
            color var(--transition-fast),
            border-color var(--transition-fast);
    }

    .tab:hover {
        color: var(--text-primary);
    }

    .tab.active {
        color: var(--accent-primary);
        border-bottom-color: var(--accent-primary);
    }

    .tab-badge {
        font-size: var(--font-size-xs);
        background: var(--bg-highlight);
        color: var(--text-secondary);
        padding: 1px 6px;
        border-radius: var(--radius-full);
    }

    /* ── Breadcrumb Bar ── */
    .breadcrumb-bar {
        display: flex;
        align-items: center;
        gap: 14px;
        padding: 8px 0 10px;
    }

    .back-nav-btn {
        display: flex;
        align-items: center;
        gap: 6px;
        padding: 6px 12px;
        border-radius: var(--radius-md);
        background: var(--bg-elevated);
        border: 1px solid var(--border-color);
        color: var(--text-primary);
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-medium);
        cursor: pointer;
        transition:
            background var(--transition-fast),
            border-color var(--transition-fast);
    }

    .back-nav-btn:hover {
        background: var(--bg-highlight);
        border-color: var(--accent-primary);
    }

    .breadcrumb-trail {
        display: flex;
        align-items: center;
        gap: 8px;
        overflow-x: auto;
    }

    .breadcrumb-sep {
        color: var(--text-subdued);
        font-size: var(--font-size-sm);
    }

    .breadcrumb-item {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        background: none;
        border: none;
        color: var(--text-secondary);
        font-size: var(--font-size-sm);
        cursor: pointer;
        padding: 3px 6px;
        border-radius: var(--radius-sm);
        white-space: nowrap;
    }

    .breadcrumb-item:hover {
        color: var(--text-primary);
        background: var(--bg-highlight);
    }

    .breadcrumb-item.active {
        color: var(--accent-primary);
        font-weight: var(--font-weight-semibold);
    }

    /* ── Content Area ── */
    .discover-content {
        flex: 1;
        overflow-y: auto;
        padding: var(--spacing-lg) var(--spacing-xl) 60px;
    }

    /* ── States ── */
    .empty-state,
    .loading-state,
    .error-state,
    .no-results {
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        text-align: center;
        padding: 80px 20px;
        color: var(--text-secondary);
    }

    .empty-state p,
    .loading-state p,
    .error-state p,
    .no-results p {
        font-size: var(--font-size-lg);
        margin: 16px 0 6px;
        color: var(--text-primary);
    }

    .hint {
        font-size: var(--font-size-base);
        color: var(--text-subdued);
    }

    .spinner {
        width: 34px;
        height: 34px;
        border: 3px solid var(--border-color);
        border-top-color: var(--accent-primary);
        border-radius: 50%;
        animation: spin 0.8s linear infinite;
    }

    .spinner-tiny {
        width: 14px;
        height: 14px;
        border: 2px solid var(--border-color);
        border-top-color: var(--accent-primary);
        border-radius: 50%;
        animation: spin 0.8s linear infinite;
    }

    @keyframes spin {
        to {
            transform: rotate(360deg);
        }
    }

    /* ── Sections & Tables ── */
    .section-block {
        margin-bottom: var(--spacing-xl);
    }

    .section-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        margin-bottom: var(--spacing-md);
    }

    .section-header h2 {
        font-size: 1.4rem;
        font-weight: var(--font-weight-bold);
        margin: 0;
        color: var(--text-primary);
    }

    .view-all-link {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        background: none;
        border: none;
        color: var(--accent-primary);
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-medium);
        cursor: pointer;
    }

    .view-all-link:hover {
        text-decoration: underline;
    }

    /* ── Song Table (Song > Album > Artist Navigation) ── */

    /* ── Save-to-Library Heart Button ── */

    .truncate {
        display: block;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    /* ── Card Grid ── */

    /* ── Detail Page (Album & Artist) ── */
    .detail-page {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-lg);
    }

    .hero-header {
        display: flex;
        gap: var(--spacing-lg);
        align-items: flex-end;
        padding: 24px;
        border-radius: var(--radius-lg);
        background: linear-gradient(
            180deg,
            var(--bg-surface) 0%,
            var(--bg-base) 100%
        );
    }

    .hero-cover {
        width: 200px;
        height: 200px;
        border-radius: var(--radius-md);
        overflow: hidden;
        flex-shrink: 0;
        box-shadow: var(--shadow-lg);
    }

    .hero-cover img {
        width: 100%;
        height: 100%;
        object-fit: cover;
    }

    .cover-fallback {
        width: 100%;
        height: 100%;
        background: var(--bg-highlight);
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
    }

    .hero-info {
        flex: 1;
        min-width: 0;
        display: flex;
        flex-direction: column;
        gap: 8px;
    }

    .hero-eyebrow {
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
        letter-spacing: 0.06em;
        text-transform: uppercase;
        display: flex;
        align-items: center;
        gap: 8px;
    }

    .library-badge {
        display: inline-flex;
        align-items: center;
        gap: 4px;
        font-size: var(--font-size-xs);
        background: var(--accent-subtle);
        color: var(--accent-primary);
        padding: 2px 8px;
        border-radius: var(--radius-full);
        font-weight: var(--font-weight-medium);
        letter-spacing: normal;
        text-transform: none;
    }

    .hero-title {
        font-size: 3rem;
        font-weight: var(--font-weight-bold);
        margin: var(--spacing-sm) 0;
        color: var(--text-primary);
        line-height: 1.1;
    }

    .hero-meta-line {
        display: flex;
        align-items: center;
        gap: 8px;
        font-size: var(--font-size-base);
        color: var(--text-secondary);
        flex-wrap: wrap;
    }

    .artist-pill-btn {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding: 4px 10px;
        border-radius: var(--radius-full);
        background: var(--bg-highlight);
        border: 1px solid var(--border-color);
        color: var(--text-primary);
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-medium);
        cursor: pointer;
        transition:
            background var(--transition-fast),
            border-color var(--transition-fast);
    }

    .artist-pill-btn:hover {
        background: var(--accent-primary);
        border-color: var(--accent-primary);
        color: var(--text-on-accent, #000);
    }

    .meta-dot {
        color: var(--text-subdued);
    }

    .hero-actions {
        display: flex;
        align-items: center;
        flex-wrap: wrap;
        gap: var(--spacing-sm);
        margin-top: var(--spacing-md);
    }

    .hero-actions :global(.btn-primary:disabled),
    .hero-actions :global(.btn-secondary:disabled) {
        opacity: 0.6;
        cursor: not-allowed;
        transform: none;
    }

    /* ── Biography Section ── */

    /* ── Mobile ── */
    :global(html.layout-mobile) .discover-header {
        padding: var(--spacing-xs) var(--spacing-md) 0;
    }

    :global(html.layout-mobile) .header-title-group {
        display: none;
    }

    :global(html.layout-mobile) .header-row {
        flex-direction: row;
        align-items: center;
        justify-content: flex-start;
        gap: 6px;
        margin-bottom: var(--spacing-xs);
    }

    :global(html.layout-mobile) .provider-badge {
        padding: 4px 10px;
        font-size: var(--font-size-xs);
    }

    :global(html.layout-mobile) .search-composite {
        flex-direction: row;
        align-items: center;
        gap: var(--spacing-xs);
    }

    :global(html.layout-mobile) .search-bar {
        flex: 1;
        min-width: 0;
        min-height: 44px;
    }

    :global(html.layout-mobile) .provider-select-wrapper {
        flex: 0 0 auto;
        max-width: 132px;
        min-height: 44px;
    }

    :global(html.layout-mobile) .search-composite select,
    :global(html.layout-mobile) .provider-select {
        width: 100%;
        min-height: 44px;
        text-overflow: ellipsis;
    }

    :global(html.layout-mobile) .discover-content {
        padding: var(--spacing-md) var(--spacing-md) calc(var(--spacing-lg) + var(--bottom-chrome-inset, 0px) + var(--safe-area-bottom, 0px));
    }

    :global(html.layout-mobile) .tab-bar {
        overflow-x: auto;
        white-space: nowrap;
        -webkit-overflow-scrolling: touch;
        gap: 4px;
        padding-bottom: 0;
        scrollbar-width: none;
    }

    :global(html.layout-mobile) .tab-bar::-webkit-scrollbar {
        display: none;
    }

    :global(html.layout-mobile) .tab {
        position: relative;
        min-height: 44px;
        height: 44px;
        padding: 0 12px;
        border-radius: 0;
        border-bottom: none;
        background: transparent;
    }

    :global(html.layout-mobile) .tab.active::after {
        content: "";
        position: absolute;
        left: 8px;
        right: 8px;
        bottom: 0;
        height: 2px;
        border-radius: 2px 2px 0 0;
        background-color: var(--accent-primary);
    }

    :global(html.layout-mobile) .breadcrumb-item:not(:last-child),
    :global(html.layout-mobile) .breadcrumb-sep {
        display: none;
    }

    :global(html.layout-mobile) .back-nav-btn,
    :global(html.layout-mobile) .clear-btn {
        min-width: 44px;
        min-height: 44px;
        align-items: center;
        justify-content: center;
        margin-right: -10px;
    }

    :global(html.layout-mobile) .breadcrumb-item {
        min-height: 44px;
        min-width: 44px;
        padding: 8px 10px;
    }

    :global(html.layout-mobile) .hero-header {
        flex-direction: column;
        align-items: stretch;
        text-align: left;
        padding: var(--spacing-md);
        gap: 12px;
    }

    :global(html.layout-mobile) .hero-cover {
        width: 168px;
        height: 168px;
        align-self: center;
    }

    :global(html.layout-mobile) .hero-eyebrow,
    :global(html.layout-mobile) .hero-meta-line,
    :global(html.layout-mobile) .hero-actions {
        justify-content: flex-start;
    }

    :global(html.layout-mobile) .hero-title {
        font-size: 1.375rem;
        overflow-wrap: anywhere;
        word-break: break-word;
    }

    .discover-action-btn {
        margin-top: var(--spacing-sm);
        min-height: 44px;
        padding: var(--spacing-sm) var(--spacing-lg);
        border-radius: var(--radius-full);
        background: var(--accent-primary);
        color: var(--text-on-accent, #000000);
        font-weight: var(--font-weight-semibold);
        font-size: var(--font-size-base);
        border: none;
        cursor: pointer;
    }

    :global(html.layout-mobile) .artist-pill-btn,
    :global(html.layout-mobile) .view-all-link {
        min-height: 44px;
    }

    :global(html.layout-mobile) .hero-actions :global(.btn-primary),
    :global(html.layout-mobile) .hero-actions :global(.btn-secondary) {
        min-height: 44px;
    }

    @media (hover: none), (pointer: coarse) {
    }

    /* ── Focus-Visible for D-Pad & Keyboard ── */
    .tab:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: -2px;
        color: var(--text-primary);
        background: var(--bg-elevated);
        border-radius: var(--radius-sm);
    }

    .back-nav-btn:focus-visible,
    .breadcrumb-item:focus-visible,
    .view-all-link:focus-visible,
    .artist-pill-btn:focus-visible,
    .clear-btn:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
    }

    /* ── Landscape Tablet & Smart TV Overrides ── */
    :global(html.layout-wide-mobile) .header-row,
    :global(html.layout-tv) .header-row {
        flex-direction: row;
        align-items: center;
    }

    :global(html.layout-wide-mobile) .search-composite,
    :global(html.layout-tv) .search-composite {
        flex-direction: row;
        align-items: center;
    }

    :global(html.layout-wide-mobile) .search-composite select,
    :global(html.layout-tv) .search-composite select {
        width: auto;
    }

    :global(html.layout-wide-mobile) .hero-header,
    :global(html.layout-tv) .hero-header {
        flex-direction: row;
        align-items: flex-end;
        text-align: left;
        padding: 24px;
        gap: var(--spacing-lg);
    }

    :global(html.layout-wide-mobile) .hero-meta-line,
    :global(html.layout-tv) .hero-meta-line {
        justify-content: flex-start;
    }

    :global(html.layout-tv) .hero-cover {
        width: 200px;
        height: 200px;
    }

    :global(html.layout-tv) .discover-header,
    :global(html.layout-tv) .discover-content {
        padding-left: max(var(--spacing-xl), var(--tv-overscan-x, 24px));
        padding-right: max(var(--spacing-xl), var(--tv-overscan-x, 24px));
    }
</style>
