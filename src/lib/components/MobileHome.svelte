<script lang="ts">
    import { HEARTS } from "$lib/hearts";
    import { onMount } from "svelte";
    import {
        tracks,
        albums,
        playlists as libraryPlaylists,
        getAlbumCoverFromTracks,
        getTrackAlbumCover,
    } from "$lib/stores/library";
    import {
        getTracksByAlbum,
        getPlaylistTracks,
        type Album,
        type Playlist,
        type Track,
    } from "$lib/api/tauri";
    import {
        addAndScanMusicFolder,
        rescanLibraryFromHome,
    } from "$lib/stores/homeLibraryActions";
    import {
        playTracks,
        currentAlbumId,
        currentTrack,
        currentTrackId,
        currentPlaylistId,
        isPlaying,
        togglePlay,
    } from "$lib/stores/player";
    import {
        goToAlbumDetail,
        goToArtistDetail,
        goToPlaylistDetail,
        activeHeroKey,
        goToSettings,
        goToLikedSongs,
        goToSubsonic,
        goToListenBrainz,
        goToAudiobooks,
        goToItem,
        goToPodcasts,
    } from "$lib/stores/view";
    import { contextMenu, isStatsWrappedOpen } from "$lib/stores/ui";
    import { isScanning } from "$lib/stores/progressiveScan";
    import { isTV } from "$lib/stores/mobile";
    import { subsonicConnected } from "$lib/stores/subsonic";
    import { customArtworks } from "$lib/stores/customArtwork";
    import { appSettings } from "$lib/stores/settings";
    import { pluginDrawerOpen } from "$lib/stores/plugin-drawer";
    import { likedTrackIds } from "$lib/stores/liked";
    import { pinnedItems } from "$lib/stores/pinned";
    import { playlistCovers } from "$lib/stores/playlistCovers";
    import { homeLayout } from "$lib/stores/homeLayout";
    import {
        topTracks,
        topAlbums,
        recentlyPlayed,
        continueListening,
        recentlyAddedAlbums,
        statsSummary,
        loadActivityData,
    } from "$lib/stores/activity";
    import {
        getCachedCharts,
        getHomeGreetingKey,
        dedupeRecentlyAddedAlbums,
    } from "$lib/stores/home";
    import type { ChartData, AudionApiTrack } from "$lib/api/audion-api";
    import { buildAlbumContextMenu, buildTrackContextMenu, isTrackUnavailable } from "$lib/menus/contextMenus";
    import { longpress } from "$lib/actions/longpress";
    import ArtistLinks from "$lib/components/ArtistLinks.svelte";
    import StatsWidget from "$lib/components/desktophome/StatsWidget.svelte";
    import CustomizeMenu from "$lib/components/desktophome/CustomizeMenu.svelte";
    import EmptyState from "./EmptyState.svelte";
    import SyncStatus from "./SyncStatus.svelte";
    import { refKey, session, startSignIn, type Card } from "$lib/auralis/api";
    import { playingKey } from "$lib/auralis/play";
    import { books, following, itemMenu, playCard, podcasts, underWay } from "$lib/auralis/spoken";
    import { actionIcon, actionWords, features, isFeatures, isSection, loadPicks, picks, shelfTitle, whyWords, type Shelf } from "$lib/auralis/picks";
    import { forgotten, inJumpBackIn, loadHome, madeHere, quick, tileIcon, tileWords, type Tile } from "$lib/auralis/home";
    import { goToMix, goToMixes } from "$lib/stores/view";
    import { loadMixes, mixMenu, mixOn, mixShelf, mixWords, toggleMix } from "$lib/auralis/mixes";
    import MixCover from "$lib/auralis/MixCover.svelte";
    import Cover from "$lib/auralis/Cover.svelte";
    import Features from "$lib/auralis/Features.svelte";
    import HomeNotice from "$lib/auralis/HomeNotice.svelte";
    import NewMark from "$lib/auralis/NewMark.svelte";
    import OtherQueue from "$lib/auralis/OtherQueue.svelte";
    import { resumable } from "$lib/auralis/resume";
    import SongRows from "$lib/auralis/SongRows.svelte";
    import { loadTop } from "$lib/auralis/top";
    import TopPlayed from "$lib/auralis/TopPlayed.svelte";
    import Icon from "$lib/components/Icon.svelte";
    import { _, locale } from "svelte-i18n";

    $: currentMonthName = new Intl.DateTimeFormat($locale || "en", { month: "long" }).format(new Date());
    $: greetingKey = getHomeGreetingKey();

    let showCustomizeMenu = false;
    let charts: ChartData[] = [];
    let loadingCharts = true;
    let expandedCharts: Record<string, boolean> = {};

    // Home stays open for days: what it recommends is asked for again when it is looked at.
    const again = () => {
        if (document.hidden) return;
        void loadPicks();
        void loadTop();
        void loadHome();
    };

    onMount(async () => {
        void loadPicks();
        void loadHome();
        void loadMixes();
        loadActivityData();
        try {
            charts = await getCachedCharts();
        } finally {
            loadingCharts = false;
        }
    });

    $: playingAlbumId = $currentAlbumId;
    $: playingTrackId = $currentTrackId;
    $: playing = $isPlaying;
    $: pausedAlbumId = !playing ? playingAlbumId : null;
    $: pausedTrackId = !playing ? playingTrackId : null;

    $: displayAddedAlbums = dedupeRecentlyAddedAlbums($recentlyAddedAlbums, $quick.flatMap(({ album }) => album ?? []));
    // What was left long ago is in Jump Back In.
    $: begun = $underWay.filter(({ ref }) => !$inJumpBackIn.has(refKey(ref)));
    $: topTrackList = $topTracks.map((t) => t.track);

    $: pinnedAlbums = $pinnedItems.albums
        .map((id) => $albums.find((a) => a.id === id))
        .filter((a): a is Album => !!a);

    $: pinnedPlaylists = $pinnedItems.playlists
        .map((id) => $libraryPlaylists.find((p) => p.id === id))
        .filter((p): p is Playlist => !!p);

    $: pinnedItemsList = [
        ...pinnedAlbums.map((album) => ({ type: "album" as const, id: album.id, data: album })),
        ...pinnedPlaylists.map((playlist) => ({ type: "playlist" as const, id: playlist.id, data: playlist })),
    ];

    $: isLibraryEmpty = $tracks.length === 0 && $albums.length === 0 && pinnedItemsList.length === 0 && !$session.signed_in;

    // Reassign reactive getters so custom artwork updates re-render images immediately
    $: getAlbumArt = (album: Album): string | null => {
        void $customArtworks;
        return getAlbumCoverFromTracks(album.id);
    };

    $: getTrackArt = (track: Track): string | null => {
        void $customArtworks;
        return getTrackAlbumCover(track.id);
    };

    function initialsFromName(name: string): string {
        if (!name) return "PL";
        const parts = name.trim().split(/\s+/);
        return parts.slice(0, 2).map((p) => p[0]?.toUpperCase() ?? "").join("") || name.slice(0, 2).toUpperCase();
    }

    function hashToColor(str: string): string {
        let h = 0;
        for (let i = 0; i < str.length; i++) h = (h << 5) - h + str.charCodeAt(i);
        return `hsl(${Math.abs(h) % 360} 30% 30%)`;
    }

    function generateSvgCover(name: string, size = 256): string {
        const initials = initialsFromName(name);
        const bg = hashToColor(name || "playlist");
        const svg =
            `<svg xmlns='http://www.w3.org/2000/svg' width='${size}' height='${size}' viewBox='0 0 ${size} ${size}'>` +
            `<rect width='100%' height='100%' fill='${bg}'/>` +
            `<text x='50%' y='50%' dominant-baseline='middle' text-anchor='middle' font-family='Inter, system-ui, sans-serif' font-size='${Math.floor(size / 3)}' fill='white' font-weight='700'>${initials}</text>` +
            `</svg>`;
        return `data:image/svg+xml;base64,${btoa(unescape(encodeURIComponent(svg)))}`;
    }

    function getPlaylistCover(playlist: Playlist): string {
        return $playlistCovers?.[playlist.id] ?? playlist.cover_url ?? generateSvgCover(playlist.name || "Playlist");
    }

    async function playAlbum(album: Album) {
        if (playingAlbumId === album.id) {
            togglePlay();
            return;
        }
        try {
            const albumTracks = await getTracksByAlbum(album.id);
            if (albumTracks.length > 0) {
                playTracks(albumTracks, 0, {
                    type: "album",
                    albumId: album.id,
                    displayName: album.name,
                });
            }
        } catch (err) {
            console.error("Failed to play album:", err);
        }
    }

    function playTile({ album, card, here, open }: Tile) {
        if (album) void playAlbum(album);
        else if (here) togglePlay();
        else if (card) void playCard(card);
        else open();
    }

    function openTileMenu({ album, card }: Tile, x: number, y: number) {
        if (album) openAlbumMenu(album, x, y);
        else if (card) openCardMenu(card, x, y);
    }

    async function playPlaylist(playlist: Playlist) {
        if ($currentPlaylistId === playlist.id && $isPlaying) {
            togglePlay();
            return;
        }
        try {
            const playlistTracks = await getPlaylistTracks(playlist.id);
            if (playlistTracks.length > 0) {
                playTracks(playlistTracks, 0, {
                    type: "playlist",
                    playlistId: playlist.id,
                    displayName: playlist.name,
                });
            }
        } catch (err) {
            console.error("Failed to play playlist:", err);
        }
    }

    function handlePlayRecentlyPlayed(index: number) {
        playTracks($recentlyPlayed, index);
    }

    function handlePlayContinueListening(index: number) {
        playTracks($continueListening, index);
    }

    function handlePlayTopTrack(index: number) {
        playTracks(topTrackList, index);
    }

    function playApiTrack(apiTrack: AudionApiTrack, chartItems: AudionApiTrack[]) {
        const mappedTracks = chartItems.map((t) => ({
            id: t.id,
            title: t.title,
            artist: t.artist,
            album: t.album || "",
            album_id: null,
            duration: (t.durationMs || 0) / 1000,
            path: t.tidalId ? `tidal://${t.tidalId}` : "",
            cover_url: t.coverUrl,
            source_type: "tidal",
            external_id: t.tidalId,
        } as unknown as Track));

        const index = chartItems.findIndex((t) => t.id === apiTrack.id);
        playTracks(mappedTracks, index);
    }

    function toggleChartExpanded(key: string) {
        expandedCharts = { ...expandedCharts, [key]: !expandedCharts[key] };
    }

    function openAlbumMenu(album: Album, x: number, y: number) {
        contextMenu.set({
            visible: true,
            x,
            y,
            items: buildAlbumContextMenu({
                album,
                showPlay: true,
                showGoToArtist: true,
                showPin: true,
                onPlay: playAlbum,
                t: $_,
            }),
        });
    }

    function openTrackMenu(track: Track, index: number, list: Track[], x: number, y: number) {
        contextMenu.set({
            visible: true,
            x,
            y,
            items: buildTrackContextMenu({
                track,
                trackIndex: index,
                sortedTracks: list,
                isUnavailable: isTrackUnavailable(track),
                variant: "home",
                t: $_,
            }),
        });
    }

    function handleKeydown(e: KeyboardEvent, callback: () => void) {
        if (e.target !== e.currentTarget) return;
        if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            callback();
        }
    }

    function openCardMenu(card: Card, x: number, y: number) {
        contextMenu.set({ visible: true, x, y, items: itemMenu(card, $_) });
    }

    function handleContainerClick(e: MouseEvent, callback: () => void) {
        const target = e.target as HTMLElement;
        if (target.closest(".link") || target.closest("button")) {
            return;
        }
        callback();
    }

    function syncTvArtistTabindex(node: HTMLElement, tv: boolean) {
        let observer: MutationObserver | null = null;

        const apply = (isTvMode: boolean) => {
            const chips = node.querySelectorAll<HTMLElement>(
                '[role="button"] .artist-chip, [role="button"] .artist-tap-more'
            );
            for (const el of chips) {
                if (isTvMode) {
                    el.setAttribute("tabindex", "-1");
                } else if (el.classList.contains("artist-tap-more")) {
                    el.setAttribute("tabindex", "0");
                } else {
                    el.removeAttribute("tabindex");
                }
            }
        };

        const setup = (isTvMode: boolean) => {
            observer?.disconnect();
            observer = null;
            apply(isTvMode);
            if (isTvMode) {
                observer = new MutationObserver(() => apply(true));
                observer.observe(node, { childList: true, subtree: true });
            }
        };

        setup(tv);

        return {
            update(nextTv: boolean) {
                setup(nextTv);
            },
            destroy() {
                observer?.disconnect();
            },
        };
    }

    async function handleAddFolder() {
        await addAndScanMusicFolder($_);
    }

    async function handleRescan() {
        await rescanLibraryFromHome($_);
    }
</script>

<!-- Books, podcasts and episodes, in the same cards as albums -->
{#snippet cardShelf(title: string, cards: Card[], all?: () => void)}
    {#if cards.length > 0}
        <section class="carousel-section">
            {#if all}
                <div class="section-title-row">
                    <h2 class="section-title">{title}</h2>
                    <button type="button" class="section-link" on:click={all}>{$_("home.viewAll")}</button>
                </div>
            {:else}
                <h2 class="section-title">{title}</h2>
            {/if}
            <div class="carousel-container">
                {#each cards.slice(0, 16) as card (refKey(card.ref))}
                    {@const key = refKey(card.ref)}
                    {@const here = $playingKey === key}
                    <div
                        class="spotify-card"
                        role="button"
                        tabindex="0"
                        aria-label={card.title}
                        use:longpress={{ onLongPress: ({ clientX, clientY }) => openCardMenu(card, clientX, clientY) }}
                        on:click={(e) => handleContainerClick(e, () => goToItem(key))}
                        on:keydown={(e) => handleKeydown(e, () => goToItem(key))}
                    >
                        <div class="card-art">
                            <Cover art={card.art} kind={card.kind} progress={card.progress} />
                            <button
                                type="button"
                                class="card-play-btn"
                                class:active={here}
                                aria-label={here && playing ? $_("common.pause") : $_("common.play")}
                                on:click|stopPropagation={() => void (here ? togglePlay() : playCard(card))}
                            >
                                <Icon name={here && playing ? "pause" : "play"} size={18} />
                            </button>
                        </div>
                        <span class="card-title truncate-text" class:accent={here}>{card.title}</span>
                        <span class="card-subtitle truncate-text">{card.sub ?? ""}</span>
                    </div>
                {/each}
            </div>
        </section>
    {/if}
{/snippet}

{#snippet mixesShelf()}
    {#if $mixShelf.length > 0}
        <section class="carousel-section">
            <div class="section-title-row">
                <h2 class="section-title">{$_("auralis.mixes")}</h2>
                <button type="button" class="section-link" on:click={goToMixes}>{$_("home.viewAll")}</button>
            </div>
            <div class="carousel-container">
                {#each $mixShelf.slice(0, 16) as mix (mix.id)}
                    {@const here = $mixOn === mix.id}
                    <div
                        class="spotify-card"
                        role="button"
                        tabindex="0"
                        aria-label={mix.name}
                        use:longpress={{ onLongPress: ({ clientX, clientY }) => contextMenu.set({ visible: true, x: clientX, y: clientY, items: mixMenu(mix, $_) }) }}
                        on:click={(e) => handleContainerClick(e, () => goToMix(mix.id))}
                        on:keydown={(e) => handleKeydown(e, () => goToMix(mix.id))}
                    >
                        <div class="card-art">
                            <MixCover covers={mix.covers} />
                            {#if mix.count > 0}
                                <button
                                    type="button"
                                    class="card-play-btn"
                                    class:active={here}
                                    aria-label={here && playing ? $_("common.pause") : $_("common.play")}
                                    on:click|stopPropagation={() => toggleMix(mix.id, $_)}
                                >
                                    <Icon name={here && playing ? "pause" : "play"} size={18} />
                                </button>
                            {/if}
                        </div>
                        <span class="card-title truncate-text" class:accent={here}>{mix.name}</span>
                        <span class="card-subtitle truncate-text">{mixWords(mix, $_)}</span>
                    </div>
                {/each}
            </div>
        </section>
    {/if}
{/snippet}

<!-- Albums, books and podcasts together -->
{#snippet tileShelf(title: string, tiles: Tile[])}
    {#if tiles.length > 0}
        <section class="carousel-section">
            <h2 class="section-title">{title}</h2>
            <div class="carousel-container">
                {#each tiles as tile (tile.key)}
                    {@const art = tile.album && getAlbumArt(tile.album)}
                    <div
                        class="spotify-card"
                        role="button"
                        tabindex="0"
                        aria-label={tile.title}
                        use:longpress={{ onLongPress: ({ clientX, clientY }) => openTileMenu(tile, clientX, clientY) }}
                        on:click={(e) => handleContainerClick(e, tile.open)}
                        on:keydown={(e) => handleKeydown(e, tile.open)}
                    >
                        <div class="card-art">
                            {#if art}
                                <img src={art} alt="" loading="lazy" decoding="async" />
                            {:else}
                                <Cover art={tile.art} kind={tile.kind} progress={tile.progress} />
                            {/if}
                            <button
                                type="button"
                                class="card-play-btn"
                                class:active={tile.here}
                                aria-label={tileWords(tile, playing, $_)}
                                on:click|stopPropagation={() => playTile(tile)}
                            >
                                <Icon name={tileIcon(tile, playing)} size={18} />
                            </button>
                        </div>
                        <span class="card-title truncate-text" class:accent={tile.here}>{tile.title}</span>
                        <span class="card-subtitle truncate-text">{tile.sub ?? $_(`auralis.${tile.kind === "show" ? "podcast" : tile.kind === "book" ? "audiobook" : "album"}`)}</span>
                    </div>
                {/each}
            </div>
        </section>
    {/if}
{/snippet}

<!-- A song or a book of the library’s plays, another book or a podcast is asked for -->
{#snippet pickShelf(shelf: Shelf)}
    <section class="carousel-section">
        <h2 class="section-title">{#if !shelf.picks.some((pick) => pick.own)}<NewMark />{/if}{shelfTitle(shelf, $_)}</h2>
        {#if shelf.songs}
            <SongRows songs={shelf.songs} columns />
        {:else}
        <div class="carousel-container">
            {#each shelf.picks as pick (pick.key)}
                {@const here = $playingKey === pick.key || $currentTrack?.external_id === pick.key}
                <div
                    class="spotify-card"
                    role="button"
                    tabindex="0"
                    aria-label={pick.title}
                    on:click={(e) => handleContainerClick(e, () => pick.open())}
                    on:keydown={(e) => handleKeydown(e, () => pick.open())}
                >
                    <div class="card-art">
                        <Cover art={pick.art} kind={pick.kind} />
                        {#if !pick.own}<NewMark corner />{/if}
                        <button
                            type="button"
                            class="card-play-btn"
                            class:active={here}
                            aria-label={here && playing ? $_("common.pause") : actionWords(pick, $_)}
                            on:click|stopPropagation={() => void (here ? togglePlay() : pick.go())}
                        >
                            <Icon name={here && playing ? "pause" : actionIcon(pick)} size={18} />
                        </button>
                    </div>
                    <span class="card-title truncate-text" class:accent={here}>{pick.title}</span>
                    <span class="card-subtitle truncate-text">{pick.sub}</span>
                    {#if pick.status}
                        <span class="card-note accent" role="status">{pick.status}</span>
                    {:else if !shelf.because}
                        <span class="card-note">{whyWords(pick.why, $_)}</span>
                    {/if}
                </div>
            {/each}
        </div>
        {/if}
    </section>
{/snippet}

<svelte:document on:visibilitychange={again} />

<div class="mobile-home" use:syncTvArtistTabindex={$isTV}>
    <!-- Top Greeting + Actions, Customize, Settings -->
    <header class="home-header">
        <h1>{$_(`home.${greetingKey}`)}</h1>
        <div class="header-actions">
            {#if $isScanning}
                <div class="scanning-indicator">
                    <div class="scanning-spinner"></div>
                    <span>{$_("common.scanning")}</span>
                </div>
            {/if}
            <SyncStatus variant="mobile" size={20} />
            <button
                type="button"
                class="header-icon-btn"
                on:click={() => pluginDrawerOpen.set(true)}
                title={$_("nav.actions")}
                aria-label={$_("nav.actions")}
            >
                <Icon name="zap" size={20} />
            </button>
            {#if !isLibraryEmpty}
                <button
                    type="button"
                    class="header-icon-btn"
                    on:click={() => (showCustomizeMenu = true)}
                    title={$_("home.customize")}
                    aria-label={$_("home.customize")}
                >
                    <Icon name="sliders" size={20} />
                </button>
            {/if}
            <button
                type="button"
                class="header-icon-btn"
                on:click={goToSettings}
                title={$_("sidebar.settings")}
                aria-label={$_("sidebar.settings")}
            >
                <Icon name="settings" size={20} />
            </button>
        </div>
    </header>

    {#if showCustomizeMenu}
        <CustomizeMenu on:close={() => (showCustomizeMenu = false)} />
    {/if}

    {#if isLibraryEmpty}
        {#if $isScanning}
            <div class="empty-home">
                <div class="empty-scanning">
                    <div class="scanning-spinner large"></div>
                    <span>{$_("common.scanningMusic")}</span>
                </div>
            </div>
        {:else}
            <EmptyState
                icon="folder"
                title={$_("home.welcomeTitle")}
                description={$_("auralis.welcome")}
                actionLabel={$_("auralis.signInTitle")}
                onAction={startSignIn}
                secondaryLabel={$_("sidebar.addMusicFolder")}
                onSecondary={handleAddFolder}
            />
        {/if}
    {:else}
        <!-- Compact Single-Row Shortcut Strip (Liked Songs, Recap, Subsonic, ListenBrainz) -->
        <div class="quick-access-chips" aria-label="Quick shortcuts">
            {#if HEARTS}
            <button type="button" class="quick-chip" on:click={goToLikedSongs}>
                <span class="chip-icon accent">
                    <Icon name="heart-filled" size={16} />
                </span>
                <span>{$_("sidebar.likedSongs")}</span>
                {#if $likedTrackIds.size > 0}
                    <span class="chip-count">{$likedTrackIds.size}</span>
                {/if}
            </button>
            {/if}

            <button type="button" class="quick-chip" on:click={() => isStatsWrappedOpen.set(true)}>
                <span class="chip-icon">
                    <Icon name="star" size={16} />
                </span>
                <span>{$_("home.recap", { values: { month: currentMonthName } })}</span>
            </button>

            <button
                type="button"
                class="quick-chip"
                disabled={$isScanning}
                on:click={handleAddFolder}
                aria-label={$_("sidebar.addMusicFolder")}
            >
                <span class="chip-icon">
                    <Icon name="folder" size={16} />
                </span>
                <span>{$_("settings.addFolder", { default: "Add Folder" })}</span>
            </button>

            <button
                type="button"
                class="quick-chip"
                disabled={$isScanning}
                on:click={handleRescan}
            >
                <span class="chip-icon" class:spinning={$isScanning}>
                    <Icon name="refresh" size={15} />
                </span>
                <span>{$isScanning ? $_("common.scanning") : $_("settings.rescan", { default: "Rescan" })}</span>
            </button>

            {#if $subsonicConnected}
                <button type="button" class="quick-chip" on:click={goToSubsonic}>
                    <span class="chip-icon">
                        <Icon name="radio" size={16} />
                    </span>
                    <span>{$_("sidebar.subsonic", { default: "Subsonic" })}</span>
                </button>
            {/if}

            {#if $appSettings.listenBrainzEnabled && $appSettings.listenBrainzTokenSet}
                <button type="button" class="quick-chip" on:click={goToListenBrainz}>
                    <span class="chip-icon">
                        <Icon name="sparkles" size={16} />
                    </span>
                    <span>{$_("sidebar.recommendations")}</span>
                </button>
            {/if}
        </div>

        <!-- Customizable Home Sections (shared order/visibility with Desktop) -->
        <HomeNotice />
        {#if $resumable}<OtherQueue waiting={$resumable} card />{/if}
        {#each $homeLayout as section (section.id)}
            {#if section.visible}
                {#if section.id === "stats"}
                    {#if $statsSummary && $statsSummary.total_plays > 0}
                        <div class="home-section-pad">
                            <StatsWidget statsSummary={$statsSummary} />
                        </div>
                    {/if}
                {:else if section.id === "pinned"}
                    {#if pinnedItemsList.length > 0}
                        <section class="carousel-section">
                            <h2 class="section-title">{$_("home.pinned")}</h2>
                            <div class="carousel-container">
                                {#each pinnedItemsList as item (item.type + ":" + item.id)}
                                    {@const isAlbum = item.type === "album"}
                                    {@const isNowPlaying = isAlbum
                                        ? playingAlbumId === item.id && playing
                                        : $currentPlaylistId === item.id && playing}
                                    {@const isPaused = isAlbum
                                        ? pausedAlbumId === item.id
                                        : $currentPlaylistId === item.id && !playing}
                                    <div
                                        class="spotify-card"
                                        role="button"
                                        tabindex="0"
                                        aria-label={item.data.name}
                                        use:longpress={{
                                            onLongPress: ({ clientX, clientY }) =>
                                                isAlbum && openAlbumMenu(item.data, clientX, clientY),
                                        }}
                                        on:click={(e) =>
                                            handleContainerClick(e, () =>
                                                isAlbum
                                                    ? goToAlbumDetail(item.id)
                                                    : goToPlaylistDetail(item.id, item.data.name),
                                            )}
                                        on:keydown={(e) =>
                                            handleKeydown(e, () =>
                                                isAlbum
                                                    ? goToAlbumDetail(item.id)
                                                    : goToPlaylistDetail(item.id, item.data.name),
                                            )}
                                    >
                                        <div
                                            class="card-art"
                                            style:view-transition-name={$activeHeroKey === (isAlbum ? `album:${item.id}` : `playlist:${item.id}`) ? "active-hero-art" : "none"}
                                        >
                                            {#if isAlbum}
                                                {#if getAlbumArt(item.data)}
                                                    <img src={getAlbumArt(item.data)} alt={item.data.name} loading="lazy" decoding="async" />
                                                {:else}
                                                    <div class="art-placeholder">
                                                        <Icon name="disc" size={24} />
                                                    </div>
                                                {/if}
                                            {:else}
                                                <img src={getPlaylistCover(item.data)} alt={item.data.name} loading="lazy" decoding="async" />
                                            {/if}
                                            <button
                                                type="button"
                                                class="card-play-btn"
                                                class:active={isNowPlaying || isPaused}
                                                aria-label={isNowPlaying ? $_("common.pause") : $_("common.play")}
                                                on:click|stopPropagation={() =>
                                                    isAlbum ? playAlbum(item.data) : playPlaylist(item.data)}
                                            >
                                                <Icon name={isNowPlaying ? "pause" : "play"} size={18} />
                                            </button>
                                        </div>
                                        <span class="card-title truncate-text" class:accent={isNowPlaying || isPaused}>{item.data.name}</span>
                                        <span class="card-subtitle truncate-text">
                                            {#if isAlbum}
                                                <ArtistLinks
                                                    artist={item.data.artist || $_("common.unknownArtist")}
                                                    artists={item.data.artists}
                                                    compact
                                                    tapMenu
                                                    on:select={(e) => goToArtistDetail(e.detail)}
                                                />
                                            {:else}
                                                {$_("common.playlist")}
                                            {/if}
                                        </span>
                                    </div>
                                {/each}
                            </div>
                        </section>
                    {/if}
                {:else if section.id === "quickplay"}
                    {#if $quick.length > 0}
                        <div class="quick-play-grid">
                            {#each $quick as tile (tile.key)}
                                {@const isNowPlaying = tile.here && playing}
                                {@const art = tile.album && getAlbumArt(tile.album)}
                                <div
                                    class="quick-play-card"
                                    class:now-playing={isNowPlaying}
                                    class:paused={tile.here && !playing}
                                    role="button"
                                    tabindex="0"
                                    aria-label={tile.title}
                                    use:longpress={{
                                        onLongPress: ({ clientX, clientY }) => openTileMenu(tile, clientX, clientY),
                                    }}
                                    on:click={(e) => handleContainerClick(e, tile.open)}
                                    on:keydown={(e) => handleKeydown(e, tile.open)}
                                >
                                    <button
                                        type="button"
                                        class="quick-play-art"
                                        style:view-transition-name={tile.album && $activeHeroKey === `album:${tile.album.id}` ? "active-hero-art" : "none"}
                                        aria-label={tileWords(tile, playing, $_)}
                                        on:click|stopPropagation={() => playTile(tile)}
                                    >
                                        {#if art}
                                            <img src={art} alt="" loading="lazy" decoding="async" />
                                        {:else}
                                            <Cover art={tile.art} kind={tile.kind} size={16} progress={tile.progress} />
                                        {/if}
                                        <span class="quick-play-overlay" class:visible={tile.here} aria-hidden="true">
                                            <Icon name={tileIcon(tile, playing)} size={14} />
                                        </span>
                                    </button>
                                    <span class="quick-play-name truncate-text" class:accent={tile.here}>
                                        {tile.title}
                                    </span>
                                </div>
                            {/each}
                        </div>
                    {/if}
                {:else if section.id === "recent"}
                    {#if $forgotten}
                        {@render tileShelf($_("home.jumpBackIn"), $forgotten)}
                    {:else if $madeHere && $recentlyPlayed.length > 0}
                        <section class="carousel-section wide-cards">
                            <h2 class="section-title">{$_("home.jumpBackIn")}</h2>
                            <div class="carousel-container">
                                {#each $recentlyPlayed.slice(0, 12) as track, i (`${track.id}-${i}`)}
                                    {@const isNowPlaying = playingTrackId === track.id && playing}
                                    {@const isPaused = pausedTrackId === track.id}
                                    <div
                                        class="wide-card"
                                        class:active={isNowPlaying || isPaused}
                                        role="button"
                                        tabindex="0"
                                        aria-label={track.title || "Unknown"}
                                        use:longpress={{
                                            onLongPress: ({ clientX, clientY }) =>
                                                openTrackMenu(track, i, $recentlyPlayed.slice(0, 12), clientX, clientY),
                                        }}
                                        on:click={(e) => handleContainerClick(e, () => handlePlayRecentlyPlayed(i))}
                                        on:keydown={(e) => handleKeydown(e, () => handlePlayRecentlyPlayed(i))}
                                    >
                                        <div class="wide-card-art">
                                            {#if getTrackArt(track)}
                                                <img src={getTrackArt(track)} alt={track.title} loading="lazy" decoding="async" />
                                            {:else}
                                                <div class="art-placeholder-sm">
                                                    <Icon name="music" size={20} />
                                                </div>
                                            {/if}
                                        </div>
                                        <div class="wide-card-info">
                                            <span class="card-title truncate-text" class:accent={isNowPlaying || isPaused}>
                                                {track.title || "Unknown"}
                                            </span>
                                            <span class="card-subtitle truncate-text">
                                                <ArtistLinks
                                                    artist={track.artist}
                                                    artists={track.artists}
                                                    compact
                                                    tapMenu
                                                    on:select={(e) => goToArtistDetail(e.detail)}
                                                />
                                            </span>
                                        </div>
                                    </div>
                                {/each}
                            </div>
                        </section>
                    {/if}
                {:else if section.id === "continue"}
                    {#if begun.length > 0 || $continueListening.length > 0}
                        <section class="carousel-section wide-cards">
                            <h2 class="section-title">{$_("home.continueListening")}</h2>
                            <div class="carousel-container">
                                {#each begun as card (refKey(card.ref))}
                                    {@const key = refKey(card.ref)}
                                    {@const here = $playingKey === key}
                                    <div
                                        class="wide-card"
                                        class:active={here}
                                        role="button"
                                        tabindex="0"
                                        aria-label={card.title}
                                        use:longpress={{ onLongPress: ({ clientX, clientY }) => openCardMenu(card, clientX, clientY) }}
                                        on:click={() => void (here ? togglePlay() : playCard(card))}
                                        on:keydown={(e) => handleKeydown(e, () => void (here ? togglePlay() : playCard(card)))}
                                    >
                                        <div class="wide-card-art"><Cover art={card.art} kind={card.kind} size={20} progress={card.progress} /></div>
                                        <div class="wide-card-info">
                                            <span class="card-title truncate-text" class:accent={here}>{card.title}</span>
                                            <span class="card-subtitle truncate-text">{card.sub ?? ""}</span>
                                        </div>
                                    </div>
                                {/each}
                                {#each $continueListening.slice(0, 10) as track, i (`${track.id}-${i}`)}
                                    {@const isNowPlaying = playingTrackId === track.id && playing}
                                    {@const isPaused = pausedTrackId === track.id}
                                    <div
                                        class="wide-card"
                                        class:active={isNowPlaying || isPaused}
                                        role="button"
                                        tabindex="0"
                                        aria-label={track.album || track.title || "Unknown"}
                                        use:longpress={{
                                            onLongPress: ({ clientX, clientY }) =>
                                                openTrackMenu(track, i, $continueListening.slice(0, 10), clientX, clientY),
                                        }}
                                        on:click={(e) =>
                                            handleContainerClick(e, () => handlePlayContinueListening(i))}
                                        on:keydown={(e) =>
                                            handleKeydown(e, () => handlePlayContinueListening(i))}
                                    >
                                        <div class="wide-card-art">
                                            {#if getTrackArt(track)}
                                                <img src={getTrackArt(track)} alt={track.album || track.title} loading="lazy" decoding="async" />
                                            {:else}
                                                <div class="art-placeholder-sm">
                                                    <Icon name="music" size={20} />
                                                </div>
                                            {/if}
                                        </div>
                                        <div class="wide-card-info">
                                            <span class="card-title truncate-text" class:accent={isNowPlaying || isPaused}>
                                                {track.album || track.title || "Unknown"}
                                            </span>
                                            <span class="card-subtitle truncate-text">
                                                {track.title || track.artist || ""}
                                            </span>
                                        </div>
                                    </div>
                                {/each}
                            </div>
                        </section>
                    {/if}
                {:else if section.id === "upNext"}
                    {@render cardShelf($_("auralis.upNext"), $following)}
                {:else if isFeatures(section.id)}
                    <Features books={$features[section.id]} />
                {:else if isSection(section.id)}
                    {#each $picks.filter((shelf) => shelf.section === section.id) as shelf (shelf.key)}
                        {@render pickShelf(shelf)}
                    {/each}
                {:else if section.id === "mixes"}
                    {@render mixesShelf()}
                {:else if section.id === "audiobooks"}
                    {@render cardShelf($_("auralis.audiobooks"), $books ?? [], goToAudiobooks)}
                {:else if section.id === "podcasts"}
                    {@render cardShelf($_("auralis.podcasts"), $podcasts ?? [], goToPodcasts)}
                {:else if section.id === "added"}
                    {#if displayAddedAlbums.length > 0}
                        <section class="carousel-section">
                            <h2 class="section-title">{$_("home.recentlyAdded")}</h2>
                            <div class="carousel-container">
                                {#each displayAddedAlbums.slice(0, 16) as album (album.id)}
                                    {@const isNowPlaying = playingAlbumId === album.id && playing}
                                    {@const isPaused = pausedAlbumId === album.id}
                                    <div
                                        class="spotify-card"
                                        role="button"
                                        tabindex="0"
                                        aria-label={album.name}
                                        use:longpress={{
                                            onLongPress: ({ clientX, clientY }) => openAlbumMenu(album, clientX, clientY),
                                        }}
                                        on:click={(e) => handleContainerClick(e, () => goToAlbumDetail(album.id))}
                                        on:keydown={(e) => handleKeydown(e, () => goToAlbumDetail(album.id))}
                                    >
                                        <div
                                            class="card-art"
                                            style:view-transition-name={$activeHeroKey === `album:${album.id}` ? "active-hero-art" : "none"}
                                        >
                                            {#if getAlbumArt(album)}
                                                <img src={getAlbumArt(album)} alt={album.name} loading="lazy" decoding="async" />
                                            {:else}
                                                <div class="art-placeholder">
                                                    <Icon name="disc" size={24} />
                                                </div>
                                            {/if}
                                            <button
                                                type="button"
                                                class="card-play-btn"
                                                class:active={isNowPlaying || isPaused}
                                                aria-label={isNowPlaying ? $_("common.pause") : $_("common.play")}
                                                on:click|stopPropagation={() => playAlbum(album)}
                                            >
                                                <Icon name={isNowPlaying ? "pause" : "play"} size={18} />
                                            </button>
                                        </div>
                                        <span class="card-title truncate-text" class:accent={isNowPlaying || isPaused}>{album.name}</span>
                                        <span class="card-subtitle truncate-text link">
                                            <ArtistLinks
                                                artist={album.artist || $_("common.unknownArtist")}
                                                artists={album.artists}
                                                compact
                                                tapMenu
                                                on:select={(e) => goToArtistDetail(e.detail)}
                                            />
                                        </span>
                                    </div>
                                {/each}
                            </div>
                        </section>
                    {/if}
                {:else if section.id === "topTracks"}
                    {#if $session.signed_in}
                        <TopPlayed what="songs" />
                    {:else if $topTracks.length > 0}
                        <section class="list-section">
                            <h2 class="section-title">{$_("home.yourTopSongs")}</h2>
                            <div class="top-songs-list">
                                {#each $topTracks.slice(0, 5) as { track, play_count }, i (track.id)}
                                    {@const isNowPlaying = playingTrackId === track.id && playing}
                                    {@const isPaused = pausedTrackId === track.id}
                                    <div
                                        class="top-song-item"
                                        class:active={isNowPlaying || isPaused}
                                        role="button"
                                        tabindex="0"
                                        aria-label={track.title || "Unknown"}
                                        use:longpress={{
                                            onLongPress: ({ clientX, clientY }) =>
                                                openTrackMenu(track, i, topTrackList.slice(0, 5), clientX, clientY),
                                        }}
                                        on:click={(e) => handleContainerClick(e, () => handlePlayTopTrack(i))}
                                        on:keydown={(e) => handleKeydown(e, () => handlePlayTopTrack(i))}
                                    >
                                        <div class="song-rank" class:accent={isNowPlaying || isPaused}>{i + 1}</div>
                                        <div class="song-art">
                                            {#if getTrackArt(track)}
                                                <img src={getTrackArt(track)} alt={track.title} loading="lazy" decoding="async" />
                                            {:else}
                                                <div class="art-placeholder-xs">
                                                    <Icon name="music" size={16} />
                                                </div>
                                            {/if}
                                        </div>
                                        <div class="song-info">
                                            <span class="song-title truncate-text" class:accent={isNowPlaying || isPaused}>
                                                {track.title || "Unknown"}
                                            </span>
                                            <span class="song-subtitle truncate-text">
                                                <ArtistLinks
                                                    artist={track.artist}
                                                    artists={track.artists}
                                                    compact
                                                    tapMenu
                                                    on:select={(e) => goToArtistDetail(e.detail)}
                                                />
                                            </span>
                                        </div>
                                        <div class="song-count">{play_count}</div>
                                    </div>
                                {/each}
                            </div>
                        </section>
                    {/if}
                {:else if section.id === "topAlbums"}
                    {#if $session.signed_in}
                        <TopPlayed what="albums" />
                    {:else if $topAlbums.length > 0}
                        <section class="list-section">
                            <h2 class="section-title">{$_("home.mostPlayedAlbums")}</h2>
                            <div class="top-songs-list">
                                {#each $topAlbums.slice(0, 5) as { album, play_count }, i (album.id)}
                                    {@const isNowPlaying = playingAlbumId === album.id && playing}
                                    {@const isPaused = pausedAlbumId === album.id}
                                    <div
                                        class="top-song-item"
                                        class:active={isNowPlaying || isPaused}
                                        role="button"
                                        tabindex="0"
                                        aria-label={album.name}
                                        use:longpress={{
                                            onLongPress: ({ clientX, clientY }) => openAlbumMenu(album, clientX, clientY),
                                        }}
                                        on:click={(e) => handleContainerClick(e, () => goToAlbumDetail(album.id))}
                                        on:keydown={(e) => handleKeydown(e, () => goToAlbumDetail(album.id))}
                                    >
                                        <div class="song-rank" class:accent={isNowPlaying || isPaused}>{i + 1}</div>
                                        <div
                                            class="song-art"
                                            style:view-transition-name={$activeHeroKey === `album:${album.id}` ? "active-hero-art" : "none"}
                                        >
                                            {#if getAlbumArt(album)}
                                                <img src={getAlbumArt(album)} alt={album.name} loading="lazy" decoding="async" />
                                            {:else}
                                                <div class="art-placeholder-xs">
                                                    <Icon name="disc" size={16} />
                                                </div>
                                            {/if}
                                        </div>
                                        <div class="song-info">
                                            <span class="song-title truncate-text" class:accent={isNowPlaying || isPaused}>
                                                {album.name}
                                            </span>
                                            <span class="song-subtitle truncate-text">
                                                <ArtistLinks
                                                    artist={album.artist}
                                                    artists={album.artists}
                                                    compact
                                                    tapMenu
                                                    on:select={(e) => goToArtistDetail(e.detail)}
                                                />
                                            </span>
                                        </div>
                                        <div class="song-count">{play_count}</div>
                                    </div>
                                {/each}
                            </div>
                        </section>
                    {/if}
                {:else if section.id === "charts"}
                    {#if loadingCharts}
                        <section class="carousel-section charts-section" aria-busy="true" aria-label={$_("home.musicCharts")}>
                            <h2 class="section-title">{$_("home.musicCharts")}</h2>
                            <div class="carousel-container">
                                {#each Array(2) as _}
                                    <div class="chart-card chart-card-skeleton">
                                        <div class="chart-card-header">
                                            <div class="chart-skeleton-title shimmer-box"></div>
                                        </div>
                                        <div class="chart-card-items">
                                            {#each Array(3) as _}
                                                <div class="chart-mini-row">
                                                    <div class="mini-art shimmer-box"></div>
                                                    <div class="mini-info">
                                                        <div class="chart-skeleton-line shimmer-box"></div>
                                                        <div class="chart-skeleton-line short shimmer-box"></div>
                                                    </div>
                                                </div>
                                            {/each}
                                        </div>
                                    </div>
                                {/each}
                            </div>
                        </section>
                    {:else if charts.length > 0}
                        <section class="carousel-section charts-section">
                            <h2 class="section-title">{$_("home.musicCharts")}</h2>
                            <div class="carousel-container">
                                {#each charts as chart (chart.type || chart.displayName)}
                                    {@const chartKey = chart.type || chart.displayName}
                                    {@const isExpanded = !!expandedCharts[chartKey]}
                                    <div class="chart-card">
                                        <div class="chart-card-header">
                                            <h3>{chart.displayName}</h3>
                                            {#if chart.items && chart.items.length > 3}
                                                <button
                                                    type="button"
                                                    class="chart-expand-btn"
                                                    on:click={() => toggleChartExpanded(chartKey)}
                                                >
                                                    {isExpanded ? $_("common.showLess", { default: "Less" }) : $_("home.viewAll")}
                                                </button>
                                            {/if}
                                        </div>
                                        <div class="chart-card-items">
                                            {#if chart.items}
                                                {#each isExpanded ? chart.items.slice(0, 10) : chart.items.slice(0, 3) as item (item.id)}
                                                    {@const isNowPlaying = String(playingTrackId) === String(item.id) && playing}
                                                    <div
                                                        class="chart-mini-row"
                                                        class:active={isNowPlaying}
                                                        role="button"
                                                        tabindex="0"
                                                        aria-label={`${item.title} - ${item.artist}`}
                                                        on:click={(e) => handleContainerClick(e, () => playApiTrack(item, chart.items))}
                                                        on:keydown={(e) => handleKeydown(e, () => playApiTrack(item, chart.items))}
                                                    >
                                                        <div class="mini-art">
                                                            {#if item.coverUrl}
                                                                <img src={item.coverUrl} alt={item.title} loading="lazy" decoding="async" />
                                                            {:else}
                                                                <div class="mini-art-placeholder">
                                                                    <Icon name="music" size={18} />
                                                                </div>
                                                            {/if}
                                                        </div>
                                                        <div class="mini-info">
                                                            <span class="mini-title truncate-text" class:accent={isNowPlaying}>{item.title}</span>
                                                            <span class="mini-artist truncate-text">{item.artist}</span>
                                                        </div>
                                                        <div class="mini-play" class:accent={isNowPlaying}>
                                                            <Icon name={isNowPlaying ? "pause" : "play"} size={15} />
                                                        </div>
                                                    </div>
                                                {/each}
                                            {/if}
                                        </div>
                                    </div>
                                {/each}
                            </div>
                        </section>
                    {/if}
                {/if}
            {/if}
        {/each}
    {/if}
</div>

<style>
    .mobile-home {
        --home-pad-x: var(--spacing-md);
        flex: 1;
        overflow-y: auto;
        overflow-x: hidden;
        background-color: var(--bg-base);
        -webkit-overflow-scrolling: touch;
        -webkit-tap-highlight-color: transparent;
        user-select: none;
        scroll-padding-block: 16px;
        padding-bottom: calc(var(--spacing-lg) + var(--bottom-chrome-inset, 0px) + var(--safe-area-bottom, 0px));
    }

    .home-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        padding: var(--spacing-md) var(--home-pad-x) var(--spacing-sm);
        gap: 12px;
    }

    .home-header h1 {
        font-size: 1.5rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        margin: 0;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .header-actions {
        display: flex;
        align-items: center;
        gap: 2px;
        flex-shrink: 0;
    }

    .header-icon-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
        border-radius: var(--radius-full);
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-secondary);
        background: none;
        border: none;
        cursor: pointer;
        transition: background-color var(--transition-fast), color var(--transition-fast);
        -webkit-tap-highlight-color: transparent;
    }

    .header-icon-btn:hover,
    .header-icon-btn:active {
        color: var(--text-primary);
        background-color: var(--surface-subtle-hover);
    }

    .scanning-indicator {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
        color: var(--accent-primary);
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-medium);
        padding: 0 var(--spacing-xs);
    }

    .scanning-spinner {
        width: 16px;
        height: 16px;
        border: 2px solid color-mix(in srgb, var(--accent-primary), transparent 70%);
        border-top-color: var(--accent-primary);
        border-radius: 50%;
        animation: spin 0.8s linear infinite;
    }

    .scanning-spinner.large {
        width: 24px;
        height: 24px;
        border-width: 3px;
    }

    @keyframes spin {
        to { transform: rotate(360deg); }
    }

    /* ===== Compact Wrapping Shortcut Strip ===== */
    .quick-access-chips {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: 8px;
        padding: 2px var(--home-pad-x) var(--spacing-md);
    }

    .quick-chip {
        flex: 0 0 auto;
        display: inline-flex;
        align-items: center;
        gap: 6px;
        min-height: 38px;
        padding: 6px 12px;
        border-radius: var(--radius-full);
        background-color: var(--bg-surface);
        border: 1px solid var(--border-color);
        color: var(--text-primary);
        font-size: 0.8125rem;
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
        white-space: nowrap;
        transition: background-color var(--transition-fast), border-color var(--transition-fast);
        -webkit-tap-highlight-color: transparent;
    }

    .quick-chip:active {
        background-color: var(--bg-highlight);
    }

    .chip-icon {
        display: inline-flex;
        align-items: center;
        color: var(--text-secondary);
    }

    .chip-icon.spinning :global(svg) {
        animation: spin 0.85s linear infinite;
    }

    .quick-chip:disabled {
        opacity: 0.55;
        cursor: wait;
    }

    .chip-icon.accent {
        color: var(--accent-primary);
    }

    .chip-count {
        font-size: 0.72rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-secondary);
        font-variant-numeric: tabular-nums;
        background: var(--bg-highlight);
        padding: 1px 7px;
        border-radius: var(--radius-full);
    }

    .home-section-pad {
        padding: 0 var(--home-pad-x) var(--spacing-md);
    }

    /* ===== Quick Play Grid (2-col compact cards) ===== */
    .quick-play-grid {
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 8px;
        padding: 0 var(--home-pad-x) var(--spacing-lg);
    }

    .quick-play-card {
        display: flex;
        align-items: center;
        gap: 10px;
        background-color: var(--bg-surface);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        overflow: hidden;
        height: 56px;
        cursor: pointer;
        transition: background-color 0.2s ease, border-color 0.2s ease;
        padding: 0;
        text-align: left;
        color: var(--text-primary);
        -webkit-tap-highlight-color: transparent;
    }

    .quick-play-card:active {
        background-color: var(--bg-highlight);
    }

    .quick-play-card.now-playing,
    .quick-play-card.paused {
        border-color: color-mix(in srgb, var(--accent-primary) 50%, var(--border-color));
    }

    .quick-play-art {
        position: relative;
        width: 56px;
        height: 56px;
        flex-shrink: 0;
        overflow: hidden;
        border: none;
        padding: 0;
        background: var(--bg-highlight);
        cursor: pointer;
        display: flex;
        align-items: center;
        justify-content: center;
        color: inherit;
    }

    .quick-play-art img {
        width: 100%;
        height: 100%;
        object-fit: cover;
    }

    .quick-play-overlay {
        position: absolute;
        inset: 0;
        display: flex;
        align-items: center;
        justify-content: center;
        background: rgba(0, 0, 0, 0.45);
        color: #ffffff;
        opacity: 0;
        transition: opacity 0.15s ease;
    }

    .quick-play-overlay.visible,
    .quick-play-art:hover .quick-play-overlay {
        opacity: 1;
    }

    .quick-play-name {
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        padding-right: 10px;
        flex: 1;
        min-width: 0;
    }

    .accent {
        color: var(--accent-primary);
    }

    /* ===== Carousel Section ===== */
    .carousel-section {
        margin-bottom: var(--spacing-lg);
    }

    .section-title {
        font-size: 1.1875rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        padding: 0 var(--home-pad-x);
        margin: 0 0 var(--spacing-sm);
    }

    .section-title-row {
        display: flex;
        align-items: center;
        justify-content: space-between;
        margin-bottom: var(--spacing-xs);
        padding-right: var(--home-pad-x);
    }

    .section-title-row .section-title {
        margin: 0;
    }

    .section-link {
        min-height: 40px;
        padding: 0;
        border: none;
        background: none;
        color: var(--text-secondary);
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
    }

    .section-link:hover {
        color: var(--text-primary);
    }

    .carousel-container {
        display: flex;
        overflow-x: auto;
        gap: 12px;
        padding: 2px var(--home-pad-x) var(--spacing-sm);
        scroll-padding-inline: var(--home-pad-x);
        scroll-snap-type: x mandatory;
        -webkit-overflow-scrolling: touch;
        scrollbar-width: none;
    }

    .carousel-container::-webkit-scrollbar {
        display: none;
    }

    /* ===== Album / Pinned Card ===== */
    .spotify-card {
        flex: 0 0 auto;
        width: 148px;
        scroll-snap-align: start;
        background-color: var(--bg-surface);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        padding: 10px;
        transition: background-color 0.2s ease;
        cursor: pointer;
        text-align: left;
        color: var(--text-primary);
        -webkit-tap-highlight-color: transparent;
    }

    .spotify-card:active {
        background-color: var(--bg-highlight);
    }

    .card-art {
        width: 100%;
        aspect-ratio: 1;
        border-radius: var(--radius-sm);
        overflow: hidden;
        background-color: var(--bg-highlight);
        margin-bottom: 8px;
        position: relative;
    }

    .card-art img {
        width: 100%;
        height: 100%;
        object-fit: cover;
    }

    .card-play-btn {
        position: absolute;
        bottom: 6px;
        right: 6px;
        width: 38px;
        height: 38px;
        border-radius: 50%;
        border: none;
        background-color: var(--accent-primary);
        color: var(--text-on-accent, #000000);
        display: flex;
        align-items: center;
        justify-content: center;
        opacity: 0.92;
        cursor: pointer;
        box-shadow: var(--shadow-md);
        transition: transform 0.15s ease;
    }

    .card-play-btn:active {
        transform: scale(0.94);
    }

    .art-placeholder,
    .art-placeholder-sm,
    .art-placeholder-xs {
        width: 100%;
        height: 100%;
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
        background-color: var(--bg-highlight);
    }

    .card-title {
        display: block;
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
        margin-bottom: 2px;
    }

    .card-subtitle {
        display: block;
        font-size: var(--font-size-xs);
        color: var(--text-secondary);
    }

    .card-note {
        display: -webkit-box;
        -webkit-box-orient: vertical;
        -webkit-line-clamp: 2;
        line-clamp: 2;
        overflow: hidden;
        margin-top: 4px;
        font-size: var(--font-size-xs);
        line-height: 1.3;
        color: var(--text-subdued);
    }

    .truncate-text {
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
    }

    /* ===== Wide Card Style (Recently Played / Continue Listening) ===== */
    .wide-card {
        flex: 0 0 auto;
        width: 240px;
        scroll-snap-align: start;
        background-color: var(--bg-surface);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        display: flex;
        align-items: center;
        gap: 12px;
        padding: 8px;
        transition: background-color 0.2s ease, border-color 0.2s ease;
        -webkit-tap-highlight-color: transparent;
    }

    .wide-card.active {
        border-color: color-mix(in srgb, var(--accent-primary) 50%, var(--border-color));
    }

    .wide-card:active {
        background-color: var(--bg-highlight);
    }

    .wide-card-art {
        width: 58px;
        height: 58px;
        border-radius: var(--radius-sm);
        overflow: hidden;
        flex-shrink: 0;
        background-color: var(--bg-highlight);
    }

    .wide-card-art img {
        width: 100%;
        height: 100%;
        object-fit: cover;
    }

    .wide-card-info {
        flex: 1;
        min-width: 0;
    }

    /* ===== Ranked List Section ===== */
    .list-section {
        margin-bottom: var(--spacing-lg);
    }

    .top-songs-list {
        display: flex;
        flex-direction: column;
        padding: 0 var(--home-pad-x);
        gap: 4px;
    }

    .top-song-item {
        display: flex;
        align-items: center;
        gap: 12px;
        padding: 8px;
        border-radius: var(--radius-md);
        cursor: pointer;
        transition: background-color 0.18s ease;
        -webkit-tap-highlight-color: transparent;
    }

    .top-song-item.active {
        background-color: color-mix(in srgb, var(--accent-primary) 10%, transparent);
    }

    .top-song-item:active {
        background-color: var(--bg-highlight);
    }

    .song-rank {
        width: 24px;
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-bold);
        color: var(--text-subdued);
        text-align: center;
        font-variant-numeric: tabular-nums;
    }

    .song-art {
        width: 48px;
        height: 48px;
        border-radius: 6px;
        overflow: hidden;
        flex-shrink: 0;
        background-color: var(--bg-highlight);
    }

    .song-art img {
        width: 100%;
        height: 100%;
        object-fit: cover;
    }

    .song-info {
        flex: 1;
        min-width: 0;
    }

    .song-title {
        display: block;
        font-size: 0.9375rem;
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
    }

    .song-subtitle {
        display: block;
        font-size: var(--font-size-xs);
        color: var(--text-secondary);
    }

    .song-count {
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        color: var(--accent-primary);
        font-variant-numeric: tabular-nums;
    }

    /* ===== Charts Carousel ===== */
    .chart-card {
        width: 280px;
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-lg);
        padding: 14px;
        flex-shrink: 0;
        display: flex;
        flex-direction: column;
        gap: 12px;
    }

    .chart-card-header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 8px;
    }

    .chart-card-header h3 {
        font-size: var(--font-size-md);
        font-weight: var(--font-weight-bold);
        margin: 0;
        color: var(--text-primary);
    }

    .chart-expand-btn {
        background: none;
        border: none;
        padding: 4px 8px;
        min-height: 32px;
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold);
        color: var(--accent-primary);
        cursor: pointer;
    }

    .chart-card-items {
        display: flex;
        flex-direction: column;
        gap: 8px;
    }

    .chart-mini-row {
        display: flex;
        align-items: center;
        gap: 12px;
        padding: 6px;
        border-radius: var(--radius-sm);
        cursor: pointer;
        transition: background-color 0.2s ease;
    }

    .chart-mini-row.active {
        background-color: color-mix(in srgb, var(--accent-primary) 12%, transparent);
    }

    .chart-mini-row:active {
        background-color: var(--bg-highlight);
    }

    .mini-art {
        width: 44px;
        height: 44px;
        border-radius: 6px;
        overflow: hidden;
        background: var(--bg-highlight);
        flex-shrink: 0;
    }

    .mini-art img {
        width: 100%;
        height: 100%;
        object-fit: cover;
    }

    .mini-art-placeholder {
        width: 100%;
        height: 100%;
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
    }

    .mini-info {
        display: flex;
        flex-direction: column;
        flex: 1;
        min-width: 0;
    }

    .mini-title {
        font-size: 0.85rem;
        font-weight: var(--font-weight-semibold);
        color: var(--text-primary);
    }

    .mini-artist {
        font-size: var(--font-size-xs);
        color: var(--text-subdued);
    }

    .mini-play {
        color: var(--text-subdued);
    }

    .mini-play.accent {
        color: var(--accent-primary);
    }

    /* Skeleton Loader */
    .chart-skeleton-title {
        width: 140px;
        height: 18px;
        border-radius: var(--radius-sm);
    }

    .chart-skeleton-line {
        height: 12px;
        width: 80%;
        border-radius: var(--radius-sm);
    }

    .chart-skeleton-line.short {
        width: 55%;
        margin-top: 6px;
    }

    .shimmer-box {
        position: relative;
        overflow: hidden;
        background: var(--surface-subtle-hover);
    }

    .shimmer-box::after {
        content: "";
        position: absolute;
        inset: 0;
        background: linear-gradient(90deg, transparent 0%, rgba(255, 255, 255, 0.07) 50%, transparent 100%);
        animation: chart-shimmer 1.4s infinite;
    }

    @keyframes chart-shimmer {
        from { transform: translateX(-100%); }
        to { transform: translateX(100%); }
    }

    .empty-home {
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        padding: var(--spacing-xl);
        min-height: 300px;
    }

    .empty-scanning {
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        color: var(--accent-primary);
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-medium);
    }

    .header-icon-btn:focus-visible,
    .quick-chip:focus-visible,
    .quick-play-card:focus-visible,
    .spotify-card:focus-visible,
    .wide-card:focus-visible,
    .top-song-item:focus-visible,
    .chart-mini-row:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
    }

    /* ===== Landscape Tablet & Smart TV Overrides ===== */
    :global(html.layout-wide-mobile) .mobile-home {
        --home-pad-x: 24px;
    }

    :global(html.layout-tv) .mobile-home {
        --home-pad-x: var(--tv-overscan-x, 24px);
    }

    :global(html.layout-wide-mobile) .quick-play-grid,
    :global(html.layout-tv) .quick-play-grid {
        grid-template-columns: repeat(3, minmax(0, 1fr));
        gap: 10px;
    }

    :global(html.layout-tv) .quick-play-card {
        height: 64px;
    }

    :global(html.layout-tv) .quick-play-art {
        width: 64px;
        height: 64px;
    }

    :global(html.layout-wide-mobile) .top-songs-list,
    :global(html.layout-tv) .top-songs-list {
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: 8px 16px;
    }

    :global(html.layout-tv) .home-header h1 {
        font-size: 2rem;
    }

    :global(html.layout-tv) .section-title {
        font-size: 1.4rem;
    }

    :global(html.layout-tv) .spotify-card {
        width: 180px;
    }

    :global(html.layout-tv) .wide-card {
        width: 280px;
    }

    :global(html.layout-tv) .chart-card {
        width: 320px;
    }
</style>
