<script lang="ts" module>
    import { HEARTS } from "$lib/hearts";
    /** What a visit found and where it was left, so coming back shows it at once. */
    interface Visit { songs: any; discography: any; activeTab: any; showAllReleases: boolean; top: number }
    const visits = new Map<string, Visit>();
</script>

<script lang="ts">
    import { onDestroy, onMount } from "svelte";
    import type { Album, Track } from "$lib/api/tauri";
    import {
        getAlbumsByArtist,
        getTracksByArtist,
        formatDuration,
        getArtistMusicBrainzInfo,
        getSimilarArtistsMb,
        type MbArtistInfo,
        type MbSimilarArtist,
    } from "$lib/api/tauri";
    import { playTracks, currentTrack, isPlaying, togglePlay } from "$lib/stores/player";
    import {
        goToArtists,
        goToAlbumDetail,
        goToArtistDetail,
        goBack,
        navigationHistory,
        activeHeroKey,
        goToOutsideAlbum,
        navDirection,
    } from "$lib/stores/view";
    import AlbumGrid from "./AlbumGrid.svelte";
    import TrackList from "./track-list/TrackList.svelte";
    import MediaCard from "./MediaCard.svelte";
    import SkeletonCard from "$lib/components/common/SkeletonCard.svelte";
    import { extractPalette } from "$lib/stores/palette";
    import { likedTrackIds, toggleLikeTrack } from "$lib/stores/liked";
    import { getAlbumCoverFromTracks } from "$lib/stores/library";
    import {
        downloadTracks,
        hasDownloadableTracks,
        needsDownloadLocation,
        showDownloadResult,
        type DownloadProgress,
    } from "$lib/services/downloadService";
    import { addToast } from "$lib/stores/toast";
    import { contextMenu } from "$lib/stores/ui";
    import { buildArtistContextMenu } from "$lib/menus/contextMenus";
    import { resolveArtistPicture } from "$lib/plugins/artist-picture";
    import { loadPictures, pictureOf } from "$lib/auralis/pictures";
    import { _, locale } from "svelte-i18n";
    import { isMobile } from "$lib/stores/mobile";
    import { longpress } from "$lib/actions/longpress";
    import Icon from "$lib/components/Icon.svelte";
    import EmptyState from "./EmptyState.svelte";
    import { artUrl, session, startSignIn, type FoundAlbum, type SearchAnswer } from "$lib/auralis/api";
    import { folded, releasesOf, songsBy, toAskFor } from "$lib/auralis/artist";
    import { songTrack } from "$lib/auralis/provider";
    import { watchRequests } from "$lib/auralis/requests";
    import OutsideRows from "$lib/auralis/OutsideRows.svelte";
    import SongRows from "$lib/auralis/SongRows.svelte";

    export let artistName: string;
    /** Its MusicBrainz id, when the way here knew it: two artists can share a name. */
    export let mbid: string | undefined = undefined;

    let albums: Album[] = [];
    let tracks: Track[] = [];
    let loading = true;
    let loadError: string | null = null;
    let activeTab: "albums" | "tracks" | "about" = "albums";

    // MusicBrainz artist info
    let mbInfo: MbArtistInfo | null = null;
    let mbLoading = false;
    let mbError: string | null = null;
    let mbFetched = false;

    // Similar artists from MB
    let similarArtists: MbSimilarArtist[] = [];
    let similarLoading = false;
    let similarFetched = false;

    // What the library lacks: songs that stream, and releases to ask for
    let songs: SearchAnswer | null = null;
    let songsLoading = false;
    let songsError = "";
    let discography: FoundAlbum[] | null = null;
    let discoLoading = false;
    let discoError = "";
    let showAllReleases = false;

    // Counts the artists shown, so an answer that comes late for the one before is dropped
    let shown = 0;

    $: streamed = (songs?.songs ?? []).map(songTrack);
    $: playable = tracks.length > 0 ? tracks : streamed;
    $: outsideSongs = songs && {
        ...songs,
        songs: songs.songs.filter((s) => !tracks.some((t) => folded(t.title ?? "") === folded(s.title))),
    };
    $: releases = toAskFor(artistName, discography ?? [], albums.map((a) => a.name));
    $: main = releases.albums.filter((a) => a.type === "album" || a.type === "ep");
    $: shownReleases = { ...releases, albums: showAllReleases || main.length === 0 ? releases.albums : main };

    async function loadSongs() {
        if (songs || songsLoading || !$session.signed_in) return;
        const mine = shown;
        songsLoading = true;
        songsError = "";
        try {
            const got = await songsBy(artistName);
            if (mine !== shown) return;
            songs = got;
            // With no songs at all, its releases are what there is to see
            if (got.songs.length === 0 && tracks.length === 0 && activeTab === "tracks") activeTab = "albums";
        } catch (e) {
            if (mine === shown) songsError = e instanceof Error ? e.message : String(e);
        } finally {
            if (mine === shown) songsLoading = false;
        }
    }

    async function loadDiscography() {
        if (discography || discoLoading || !$session.signed_in) return;
        const mine = shown;
        discoLoading = true;
        discoError = "";
        try {
            const got = await releasesOf(artistName);
            if (mine === shown) discography = got;
        } catch (e) {
            if (mine === shown) discoError = e instanceof Error ? e.message : String(e);
        } finally {
            if (mine === shown) discoLoading = false;
        }
    }

    function openRelease(row: { title: string; art: string | null; ref: { target: { ids: Record<string, string> } } }) {
        const { youtubeAlbumId, mbid } = row.ref.target.ids;
        goToOutsideAlbum({ id: youtubeAlbumId ?? mbid, title: row.title, artist: artistName, cover_url: artUrl(row.art) ?? undefined });
    }

    async function loadMbInfo() {
        if (mbFetched || mbLoading) return;
        const mine = shown;
        mbLoading = true;
        mbError = null;
        try {
            const got = await getArtistMusicBrainzInfo(artistName, mbid);
            if (mine === shown) mbInfo = got;
        } catch (e: any) {
            if (mine === shown) mbError = e?.toString?.() || "Failed to load artist info";
        } finally {
            if (mine === shown) {
                mbLoading = false;
                mbFetched = true;
            }
        }
    }

    async function loadSimilarArtists() {
        if (similarFetched || similarLoading) return;
        const mine = shown;
        similarLoading = true;
        try {
            const got = await getSimilarArtistsMb(artistName, mbid);
            if (mine === shown) {
                similarArtists = got;
                similarFetched = true;
            }
        } catch (e) {
            console.warn("[ArtistDetail] Similar artists fetch failed:", e);
        } finally {
            if (mine === shown) similarLoading = false;
        }
    }

    async function loadAbout() {
        const mine = shown;
        await loadMbInfo();
        if (mine === shown && !mbError) await loadSimilarArtists();
    }

    // A tab's own things load when it is first opened
    $: if (!loading && activeTab === "albums") loadDiscography();
    $: if (!loading && activeTab === "about") loadAbout();
    // Signing in on the page brings the songs
    $: if (!loading && $session.signed_in) loadSongs();

    $: totalDuration = tracks.reduce((sum, t) => sum + (t.duration || 0), 0);

    function handleBack() {
        if ($navigationHistory.canGoBack) {
            goBack();
        } else {
            goToArtists();
        }
    }

    function retryMbInfo() {
        mbFetched = false;
        loadAbout();
    }

    async function loadArtistData() {
        const mine = shown;
        loading = true;
        loadError = null;
        try {
            const [albumData, trackData] = await Promise.all([
                getAlbumsByArtist(artistName),
                getTracksByArtist(artistName),
            ]);
            if (mine !== shown) return;
            albums = albumData;
            tracks = trackData;
            const before = visits.get(visit);
            if (before) ({ songs, discography } = before);
            if (before && $navDirection === "back") {
                ({ activeTab, showAllReleases } = before);
                requestAnimationFrame(() => requestAnimationFrame(() => page?.scrollTo(0, before.top)));
            } else {
                activeTab = albums.length > 0 || songs?.songs.length === 0 ? "albums" : "tracks";
            }
        } catch (error: any) {
            if (mine !== shown) return;
            console.error("Failed to load artist:", error);
            loadError = error?.message || error?.toString?.() || $_("common.error", { default: "Failed to load artist" });
        } finally {
            if (mine === shown) loading = false;
        }
    }

    function playArtist(from: number, shuffled?: boolean) {
        if (playable.length === 0) return;
        playTracks(playable, from, {
            type: "artist",
            artistName,
            displayName: artistName,
        }, 0, shuffled);
    }

    function handleShufflePlay() {
        playArtist(Math.floor(Math.random() * playable.length), true);
    }

    const handlePlayAll = () => playArtist(0);

    function getArtistInitial(name: string): string {
        return name.charAt(0).toUpperCase();
    }

    // Download state
    let isDownloading = false;
    let downloadProgress = "";

    // Artist picture handling
    let foundPicture: string | null = null;
    void loadPictures();
    $: artistPictureUrl = $pictureOf(artistName) ?? foundPicture;
    let failedImage = false;

    // Get artist picture URL from Tidal search
    async function getArtistPicture(name: string) {
        console.log("[ArtistDetail] getArtistPicture called for:", name);

        if (!name) {
            console.log("[ArtistDetail] No artist name provided");
            return;
        }

        try {
            const mine = shown;
            const result = await resolveArtistPicture(name);
            if (result && mine === shown) {
                foundPicture = result;
                failedImage = false;
            }
        } catch (error) {
            console.log(
                "[ArtistDetail] Failed to fetch artist picture:",
                error,
            );
        }
    }

    function handleImageError() {
        failedImage = true;
    }

    onMount(watchRequests);

    let page: HTMLElement | undefined;
    let top = 0;
    let visit = "";

    function leave() {
        if (!visit || loading) return;
        visits.delete(visit);
        visits.set(visit, { songs, discography, activeTab, showAllReleases, top });
        if (visits.size > 10) visits.delete(visits.keys().next().value!);
    }
    onDestroy(leave);

    function show(..._artist: unknown[]) {
        leave();
        visit = JSON.stringify([artistName, mbid]);
        shown++;
        top = 0;
        albums = [];
        tracks = [];
        foundPicture = null;
        failedImage = false;
        mbInfo = null;
        mbLoading = false;
        mbFetched = false;
        mbError = null;
        similarArtists = [];
        similarLoading = false;
        similarFetched = false;
        songs = null;
        songsLoading = false;
        songsError = "";
        discography = null;
        discoLoading = false;
        discoError = "";
        showAllReleases = false;
        loadArtistData();
        getArtistPicture(artistName);
    }

    $: show(artistName, mbid);

    $: hasDownloadable = hasDownloadableTracks(tracks);

    async function handleDownloadAll() {
        if (isDownloading) return;

        if (needsDownloadLocation()) {
            addToast(
                "Please configure a download location in Settings first",
                "error",
            );
            return;
        }

        isDownloading = true;
        downloadProgress = "Starting...";

        try {
            const result = await downloadTracks(
                tracks,
                (progress: DownloadProgress) => {
                    downloadProgress = `${progress.current}/${progress.total}`;
                },
            );

            showDownloadResult(result);
        } catch (error) {
            console.error("Download failed:", error);
            addToast("Download failed unexpectedly", "error");
        } finally {
            isDownloading = false;
            downloadProgress = "";
        }
    }

    function handleContextMenu(e: MouseEvent, anchorRect?: DOMRect) {
        e.preventDefault();
        contextMenu.set({
            visible: true,
            x: anchorRect ? anchorRect.left : e.clientX,
            y: anchorRect ? anchorRect.bottom : e.clientY,
            items: buildArtistContextMenu({
                artist: { name: artistName },
                showPlay: true,
                onPlay: handlePlayAll,
                t: $_,
            }),
        });
    }

    function openHeaderMenu(e: MouseEvent) {
        const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
        handleContextMenu(e, rect);
    }

    // Dynamic Ambient Hero Banner Palette
    let heroAccentColor: string | null = null;
    let heroIsLight = false;
    let heroPaletteRequestId = 0;

    function checkIsLight(hex: string, lum?: number): boolean {
        if (typeof lum === "number") {
            return lum > 0.45;
        }
        const clean = hex.replace("#", "");
        if (clean.length !== 6) return false;
        const r = parseInt(clean.slice(0, 2), 16) / 255;
        const g = parseInt(clean.slice(2, 4), 16) / 255;
        const b = parseInt(clean.slice(4, 6), 16) / 255;
        const toLinear = (c: number) => c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
        const l = 0.2126 * toLinear(r) + 0.7152 * toLinear(g) + 0.0722 * toLinear(b);
        return l > 0.45;
    }

    $: artistCoverUrl =
        artistPictureUrl && !failedImage
            ? artistPictureUrl
            : albums.length > 0
              ? getAlbumCoverFromTracks(albums[0].id)
              : artUrl(songs?.songs.find((s) => s.art)?.art);

    async function updateHeroPalette(coverUrl: string | null) {
        const thisRequestId = ++heroPaletteRequestId;
        if (!coverUrl) {
            heroAccentColor = null;
            heroIsLight = false;
            return;
        }
        try {
            const palette = await extractPalette(coverUrl);
            if (thisRequestId !== heroPaletteRequestId) return;
            if (palette && palette.length > 0) {
                heroAccentColor = palette[0].hex;
                heroIsLight = checkIsLight(palette[0].hex, palette[0].luminance) || !palette[0].isDark;
            } else {
                heroAccentColor = null;
                heroIsLight = false;
            }
        } catch (e) {
            if (thisRequestId !== heroPaletteRequestId) return;
            console.warn("[ArtistDetail] extractPalette failed:", e);
            heroAccentColor = null;
            heroIsLight = false;
        }
    }

    $: updateHeroPalette(artistCoverUrl);

    // Sticky Action Toolbar on Scroll
    let headerElement: HTMLElement | undefined = undefined;
    let isScrolledPastHero = false;

    function handleScroll(e: Event) {
        const target = e.currentTarget as HTMLElement;
        if (target && typeof target.scrollTop === "number") {
            top = target.scrollTop;
            const heroHeight = headerElement ? Math.max(120, headerElement.offsetHeight - 56) : 180;
            isScrolledPastHero = target.scrollTop >= heroHeight;
        }
    }

    $: isThisArtistPlaying =
        $isPlaying && playable.some((t) => t.id === $currentTrack?.id);

    function handlePlayPause() {
        if (isThisArtistPlaying) {
            togglePlay();
        } else {
            handlePlayAll();
        }
    }

    $: isArtistLiked =
        tracks.length > 0 && tracks.every((t) => $likedTrackIds.has(t.id));

    async function handleToggleLike() {
        if (tracks.length === 0) return;
        const shouldLike = !isArtistLiked;
        for (const t of tracks) {
            if ($likedTrackIds.has(t.id) !== shouldLike) {
                await toggleLikeTrack(t);
            }
        }
    }
</script>

<div class="artist-detail" bind:this={page} on:scroll={handleScroll}>
    {#if loading}
        <div class="artist-skeleton" aria-busy="true" aria-label={$_('artist.loading')}>
            <header class="artist-header skeleton-hero">
                <div class="skeleton-avatar-box">
                    <div class="shimmer-wave"></div>
                </div>
                <div class="skeleton-hero-info">
                    <div class="skeleton-badge shimmer-box"></div>
                    <div class="skeleton-title shimmer-box"></div>
                    <div class="skeleton-meta shimmer-box"></div>
                    <div class="skeleton-actions">
                        <div class="skeleton-btn shimmer-box"></div>
                    </div>
                </div>
            </header>
            <div class="skeleton-tabs">
                <div class="skeleton-tab shimmer-box"></div>
                <div class="skeleton-tab shimmer-box"></div>
                <div class="skeleton-tab shimmer-box"></div>
            </div>
            <div class="skeleton-cards-grid">
                {#each Array(8) as _}
                    <SkeletonCard variant="square" />
                {/each}
            </div>
        </div>
    {:else if loadError}
        <EmptyState
            icon="alert-circle"
            title={$_("artist.loadError", { default: "Failed to load artist" })}
            description={loadError}
            actionLabel={$_("common.retry", { default: "Retry" })}
            onAction={loadArtistData}
        />
    {:else}
        <!-- Sticky 56px Top Bar -->
        <div
            class="sticky-action-bar"
            class:visible={isScrolledPastHero}
            aria-label="Artist navigation and actions"
        >
            <div class="sticky-left">
                <button
                    class="top-bar-btn"
                    on:click={handleBack}
                    aria-label={$_("common.back")}
                    title={$_("common.back")}
                >
                    <Icon name="arrow-left" size={22} />
                </button>
                <div class="sticky-meta" class:revealed={isScrolledPastHero}>
                    <span class="sticky-title">{artistName}</span>
                </div>
            </div>
            <div class="sticky-right">
                {#if tracks.length > 0}
                    {#if HEARTS}
                    <button
                        class="top-bar-btn sticky-reveal"
                        class:revealed={isScrolledPastHero}
                        class:liked={isArtistLiked}
                        on:click={handleToggleLike}
                        aria-label={isArtistLiked ? $_("liked.unlike") : $_("liked.like")}
                        title={isArtistLiked ? $_("liked.unlike") : $_("liked.like")}
                    >
                        <Icon name={isArtistLiked ? "heart-filled" : "heart"} size={18} />
                    </button>
                    {/if}
                {/if}
                <button
                    class="sticky-play-btn sticky-reveal"
                    class:revealed={isScrolledPastHero}
                    on:click={handlePlayPause}
                    aria-label={isThisArtistPlaying ? $_("common.pause") : $_("artist.playAll")}
                    title={isThisArtistPlaying ? $_("common.pause") : $_("artist.playAll")}
                >
                    <Icon name={isThisArtistPlaying ? "pause" : "play"} size={18} />
                </button>
                <button
                    class="top-bar-btn"
                    on:click|stopPropagation={openHeaderMenu}
                    aria-label={$_("common.more")}
                    title={$_("common.more")}
                >
                    <Icon name={$isMobile ? "more-vertical" : "more-horizontal"} size={20} />
                </button>
            </div>
        </div>

        <header
            class="artist-header"
            class:light-hero={heroIsLight}
            style="--hero-accent-color: {heroAccentColor || 'var(--bg-surface)'};"
            on:contextmenu={handleContextMenu}
            use:longpress={{
                onLongPress: ({ clientX, clientY }) =>
                    handleContextMenu(
                        new MouseEvent("contextmenu", {
                            clientX,
                            clientY,
                            bubbles: true,
                            cancelable: true,
                        }),
                    ),
            }}
            role="banner"
            bind:this={headerElement}
        >
            <div
                class="artist-avatar"
                style:view-transition-name={$activeHeroKey === `artist:${artistName}` ? "active-hero-art" : "none"}
            >
                {#if artistPictureUrl && !failedImage}
                    <img
                        src={artistPictureUrl}
                        alt={artistName}
                        class="artist-picture"
                        on:error={handleImageError}
                    />
                {:else}
                    <span class="artist-initial"
                        >{getArtistInitial(artistName)}</span
                    >
                {/if}
            </div>
            <div class="artist-info">
                <span class="artist-type">{$_('artist.type')}</span>
                <h1 class="artist-name">{artistName}</h1>
                <div class="artist-meta">
                    {#if tracks.length > 0}
                        {#if albums.length > 0}
                            <span>{$_('artist.albums', { values: { count: albums.length } })}</span>
                            <span class="separator">•</span>
                        {/if}
                        <span>{$_('artist.songs', { values: { count: tracks.length } })}</span>
                        <span class="separator">•</span>
                        <span>{formatDuration(totalDuration)}</span>
                    {:else}
                        <span>{$_('artist.notInLibrary')}</span>
                    {/if}
                </div>
                <div class="artist-actions">
                    {#if $isMobile}
                        <div class="mobile-action-left">
                            <button
                                type="button"
                                class="mobile-icon-action"
                                on:click={handleShufflePlay}
                                disabled={playable.length === 0}
                                aria-label={$_("liked.shuffle")}
                                title={$_("liked.shuffle")}
                            >
                                <Icon name="shuffle" size={20} />
                            </button>
                            {#if tracks.length > 0}
                                {#if HEARTS}
                                <button
                                    type="button"
                                    class="mobile-icon-action"
                                    class:liked={isArtistLiked}
                                    on:click={handleToggleLike}
                                    aria-label={isArtistLiked ? $_("liked.unlike") : $_("liked.like")}
                                    title={isArtistLiked ? $_("liked.unlike") : $_("liked.like")}
                                >
                                    <Icon name={isArtistLiked ? "heart-filled" : "heart"} size={20} />
                                </button>
                                {/if}
                            {/if}
                            {#if hasDownloadable}
                                <button
                                    type="button"
                                    class="mobile-icon-action"
                                    on:click={handleDownloadAll}
                                    disabled={isDownloading}
                                    aria-label={$_("artist.downloadAll")}
                                    title={$_("artist.downloadAll")}
                                >
                                    {#if isDownloading}
                                        <div class="spinner-sm"></div>
                                    {:else}
                                        <Icon name="download" size={20} />
                                    {/if}
                                </button>
                            {/if}
                            <button
                                type="button"
                                class="mobile-icon-action"
                                on:click|stopPropagation={openHeaderMenu}
                                aria-label={$_("common.more")}
                                title={$_("common.more")}
                            >
                                <Icon name="more-vertical" size={20} />
                            </button>
                        </div>
                        <button
                            type="button"
                            class="mobile-fab-play"
                            on:click={handlePlayPause}
                            disabled={playable.length === 0}
                            aria-label={isThisArtistPlaying ? $_("common.pause") : $_("artist.playAll")}
                            title={isThisArtistPlaying ? $_("common.pause") : $_("artist.playAll")}
                        >
                            <Icon name={isThisArtistPlaying ? "pause" : "play"} size={24} />
                        </button>
                    {:else}
                        <button
                            class="btn-primary play-all-btn"
                            on:click={handlePlayAll}
                            disabled={playable.length === 0}
                        >
                            <Icon name="play" size={24} />
                            {$_('artist.playAll')}
                        </button>

                        {#if hasDownloadable}
                            <button
                                class="btn-secondary download-btn"
                                on:click={handleDownloadAll}
                                disabled={isDownloading}
                            >
                                {#if isDownloading}
                                    <div class="spinner-sm"></div>
                                    <span>{downloadProgress}</span>
                                {:else}
                                    <Icon name="download" size={24} />
                                    <span>{$_('artist.downloadAll')}</span>
                                {/if}
                            </button>
                        {/if}
                    {/if}
                </div>
            </div>
        </header>

        <div class="tabs">
            <button
                class="tab"
                class:active={activeTab === "albums"}
                on:click={() => (activeTab = "albums")}
            >
                {$_('artist.tabAlbums')}
            </button>
            <button
                class="tab"
                class:active={activeTab === "tracks"}
                on:click={() => (activeTab = "tracks")}
            >
                {$_('artist.tabTracks')}
            </button>
            <button
                class="tab"
                class:active={activeTab === "about"}
                on:click={() => (activeTab = "about")}
            >
                {$_('artist.tabAbout')}
            </button>
        </div>

        <div class="artist-content">
            {#if activeTab === "albums"}
                {#if albums.length > 0}
                    <AlbumGrid {albums} externalScroll={true} />
                {/if}
                <section class="outside" class:only={albums.length === 0}>
                    {#if albums.length > 0 && (discoLoading || discoError || releases.albums.length > 0)}
                        <h2 class="outside-title">{$_("artist.moreAlbums")}</h2>
                    {/if}
                    {#if discoLoading}
                        <div class="about-loading" role="status">
                            <div class="spinner"></div>
                            <span>{$_("artist.lookingUp")}</span>
                        </div>
                    {:else if discoError}
                        <EmptyState
                            icon="alert-circle"
                            title={$_("auralis.notLoaded")}
                            description={discoError}
                            actionLabel={$_("common.retry")}
                            onAction={loadDiscography}
                        />
                    {:else if releases.albums.length > 0}
                        <OutsideRows which="albums" found={shownReleases} on:album={(e) => openRelease(e.detail)} />
                        {#if main.length > 0 && main.length < releases.albums.length}
                            <button class="outside-more" on:click={() => (showAllReleases = !showAllReleases)}>
                                {showAllReleases
                                    ? $_("auralis.showLess")
                                    : $_("artist.showAll", { values: { count: releases.albums.length } })}
                            </button>
                        {/if}
                    {:else if discography && albums.length === 0}
                        <EmptyState
                            icon="disc"
                            title={$_("artist.noAlbumsFound", { values: { name: artistName } })}
                        />
                    {/if}
                </section>
            {:else if activeTab === "tracks"}
                {#if tracks.length > 0}
                    <TrackList
                        {tracks}
                        showAlbum={true}
                        externalScroll={true}
                        playbackContext={{
                            type: "artist",
                            artistName,
                            displayName: artistName,
                        }}
                    />
                {/if}
                <section class="outside" class:only={tracks.length === 0}>
                    {#if tracks.length > 0 && (songsLoading || songsError || outsideSongs?.songs.length)}
                        <h2 class="outside-title">{$_("artist.moreSongs")}</h2>
                    {/if}
                    {#if !$session.signed_in}
                        {#if tracks.length === 0}
                            <EmptyState
                                icon="music"
                                title={$_("auralis.signInTitle")}
                                description={$_("artist.signInHint")}
                                actionLabel={$_("auralis.signIn")}
                                onAction={startSignIn}
                            />
                        {/if}
                    {:else if songsLoading}
                        <div class="about-loading" role="status">
                            <div class="spinner"></div>
                            <span>{$_("artist.lookingForSongs")}</span>
                        </div>
                    {:else if songsError}
                        <EmptyState
                            icon="alert-circle"
                            title={$_("auralis.notLoaded")}
                            description={songsError}
                            actionLabel={$_("common.retry")}
                            onAction={loadSongs}
                        />
                    {:else if outsideSongs?.songs.length}
                        <SongRows songs={outsideSongs?.songs ?? []} />
                    {:else if songs && tracks.length === 0}
                        <EmptyState
                            icon="music"
                            title={$_("artist.noSongsFound", { values: { name: artistName } })}
                            description={songs.streaming === "unavailable" ? $_("auralis.streamingUnavailable") : ""}
                        />
                    {/if}
                </section>
            {:else}
                <!-- About tab: MusicBrainz info -->
                <div class="about-panel">
                    {#if mbLoading}
                        <div class="about-loading">
                            <div class="spinner"></div>
                            <span>{$_('artist.lookingUp')}</span>
                        </div>
                    {:else if mbError}
                        <EmptyState
                            icon="alert-circle"
                            title={$_("artist.loadError", { default: "Failed to load artist info" })}
                            description={mbError}
                            actionLabel={$_("common.retry", { default: "Retry" })}
                            onAction={retryMbInfo}
                        />
                    {:else if mbInfo}
                        {#if mbInfo.genres.length > 0}
                            <section class="about-section">
                                <h3 class="about-heading">{$_('artist.genres')}</h3>
                                <div class="genre-pills">
                                    {#each mbInfo.genres as genre}
                                        <span class="genre-pill">{genre}</span>
                                    {/each}
                                </div>
                            </section>
                        {/if}

                        {#if mbInfo.bio}
                            <section class="about-section">
                                <h3 class="about-heading">{$_('artist.about')}</h3>
                                <p class="about-bio">{mbInfo.bio}</p>
                            </section>
                        {/if}

                        {#if mbInfo.wikipedia_url}
                            <a
                                class="wiki-link"
                                href={mbInfo.wikipedia_url}
                                target="_blank"
                                rel="noopener noreferrer"
                            >
                                <Icon name="external-link" size={16} />
                                {$_('artist.readOnWikipedia')}
                            </a>
                        {/if}

                        {#if mbInfo.disambiguation}
                            <p class="about-disambiguation">
                                ({mbInfo.disambiguation})
                            </p>
                        {/if}

                        <p class="mb-attribution">{$_('artist.dataFromMusicBrainz')}</p>
                    {:else}
                        <EmptyState
                            icon="user"
                            title={$_('artist.noInfoFound')}
                        />
                    {/if}

                    <!-- ── Similar / Related Artists ── -->
                    <section class="about-section">
                        <h3 class="about-heading">{$_('artist.relatedArtists')}</h3>
                        {#if similarLoading}
                            <div class="about-loading">
                                <div class="spinner"></div>
                                <span>{$_('artist.lookingUpRelated')}</span>
                            </div>
                        {:else if similarArtists.length > 0}
                            <div class="similar-list">
                                {#each similarArtists as a}
                                    <MediaCard
                                        variant="round"
                                        primaryText={a.name}
                                        secondaryText={a.relation_type}
                                        isPinned={false}
                                        on:click={() =>
                                            goToArtistDetail(a.name)}
                                    >
                                        <svelte:fragment slot="cover">
                                            <div class="artist-initial-sm">
                                                {a.name.charAt(0).toUpperCase()}
                                            </div>
                                        </svelte:fragment>
                                        <svelte:fragment slot="extra-info">
                                            {#if a.in_library}
                                                <span
                                                    class="in-library-dot"
                                                    title="In your library"
                                                    >•</span
                                                >
                                            {/if}
                                        </svelte:fragment>
                                    </MediaCard>
                                {/each}
                            </div>
                        {:else if similarFetched}
                            <p class="about-empty-sm">
                                {$_('artist.noRelatedFound')}
                            </p>
                        {/if}
                    </section>

                </div>
            {/if}
        </div>
    {/if}
</div>

<style>
    .artist-detail {
        display: flex;
        flex-direction: column;
        height: 100%;
        overflow-y: auto;
        overflow-x: hidden;
        -webkit-overflow-scrolling: touch;
        overscroll-behavior-y: contain;
        position: relative;
    }

    .spinner {
        width: 32px;
        height: 32px;
        border: 3px solid var(--bg-highlight);
        border-top-color: var(--accent-primary);
        border-radius: 50%;
        animation: spin 1s linear infinite;
    }

    @keyframes spin {
        to {
            transform: rotate(360deg);
        }
    }

    .artist-header {
        position: relative;
        display: flex;
        gap: var(--spacing-lg);
        padding: calc(56px + var(--spacing-md)) var(--spacing-lg) var(--spacing-lg);
        background: linear-gradient(
            180deg,
            color-mix(in srgb, var(--hero-accent-color, var(--bg-surface)) 74%, var(--bg-surface) 26%) 0%,
            color-mix(in srgb, var(--hero-accent-color, var(--bg-surface)) 36%, var(--bg-base) 64%) 58%,
            var(--bg-base) 100%
        );
        overflow: hidden;
        transition: background 0.4s ease;
        flex-shrink: 0;
    }

    .artist-header > * {
        position: relative;
        z-index: 2;
    }

    .artist-header::before {
        content: "";
        position: absolute;
        inset: 0;
        pointer-events: none;
        background: radial-gradient(
            circle at 22% 35%,
            color-mix(in srgb, var(--hero-accent-color, transparent) 60%, transparent) 0%,
            transparent 72%
        );
        opacity: 0.95;
        transition: opacity 0.4s ease;
    }

    .artist-header::after {
        content: "";
        position: absolute;
        inset: 0;
        pointer-events: none;
        background: linear-gradient(
            180deg,
            rgba(0, 0, 0, 0.28) 0%,
            rgba(0, 0, 0, 0.52) 100%
        );
        opacity: 0;
        transition: opacity 0.4s ease;
        z-index: 1;
    }

    .artist-header.light-hero::after {
        opacity: 1;
    }

    /* ── Sticky Action Toolbar on Scroll (56px) ── */
    .sticky-action-bar {
        position: sticky;
        top: 0;
        z-index: var(--z-sticky, 100);
        display: flex;
        align-items: center;
        justify-content: space-between;
        padding: 0 var(--spacing-sm);
        height: 56px;
        margin-bottom: -56px;
        background: transparent;
        border-bottom: 1px solid transparent;
        transition: background-color 0.22s ease,
                    border-color 0.22s ease;
        flex-shrink: 0;
    }

    .sticky-action-bar.visible {
        background: color-mix(in srgb, var(--bg-base) 90%, transparent);
        backdrop-filter: blur(18px);
        -webkit-backdrop-filter: blur(18px);
        border-bottom-color: var(--border-subtle, var(--border-color));
    }

    :global(html.platform-android) .sticky-action-bar.visible {
        background: color-mix(in srgb, var(--bg-base) 96%, transparent);
        backdrop-filter: none;
        -webkit-backdrop-filter: none;
    }

    .sticky-left,
    .sticky-right {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
    }

    .sticky-left {
        min-width: 0;
        flex: 1;
    }

    .top-bar-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
        border-radius: var(--radius-full);
        background: color-mix(in srgb, var(--bg-elevated) 72%, transparent);
        color: var(--text-primary);
        display: flex;
        align-items: center;
        justify-content: center;
        border: none;
        cursor: pointer;
        flex-shrink: 0;
        transition: background-color var(--transition-fast), color var(--transition-fast);
    }

    .sticky-action-bar.visible .top-bar-btn {
        background: transparent;
    }

    .top-bar-btn:hover {
        background: var(--surface-subtle-hover, rgba(255, 255, 255, 0.12));
    }

    .top-bar-btn.liked {
        color: var(--accent-primary);
    }

    .sticky-reveal {
        opacity: 0;
        pointer-events: none;
        transition: opacity 0.2s ease, transform var(--transition-fast);
    }

    .sticky-reveal.revealed {
        opacity: 1;
        pointer-events: auto;
    }

    .sticky-play-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
        border-radius: var(--radius-full);
        background: var(--accent-primary);
        color: var(--text-on-accent, #fff);
        display: flex;
        align-items: center;
        justify-content: center;
        border: none;
        cursor: pointer;
        flex-shrink: 0;
        transition: transform var(--transition-fast), opacity 0.2s ease;
    }

    .sticky-play-btn:hover {
        transform: scale(1.06);
        filter: brightness(1.1);
    }

    .top-bar-btn:focus-visible,
    .sticky-play-btn:focus-visible,
    .artist-detail button:focus-visible,
    .wiki-link:focus-visible {
        outline: 2px solid var(--accent-primary);
        outline-offset: 2px;
    }

    .sticky-meta {
        display: flex;
        align-items: center;
        gap: var(--spacing-xs);
        min-width: 0;
        overflow: hidden;
        white-space: nowrap;
        text-overflow: ellipsis;
        opacity: 0;
        transition: opacity 0.2s ease;
        padding: 0 var(--spacing-xs);
    }

    .sticky-meta.revealed {
        opacity: 1;
    }

    .sticky-title {
        font-size: var(--font-size-md);
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        overflow: hidden;
        text-overflow: ellipsis;
    }

    /* ── Skeleton Shimmer Loader ── */
    .artist-skeleton {
        display: flex;
        flex-direction: column;
        height: 100%;
        width: 100%;
        overflow: hidden;
    }

    .skeleton-hero {
        background: linear-gradient(180deg, rgba(255, 255, 255, 0.04) 0%, var(--bg-base) 100%);
        pointer-events: none;
    }

    .skeleton-avatar-box {
        width: 200px;
        height: 200px;
        border-radius: var(--radius-full);
        background: rgba(255, 255, 255, 0.05);
        position: relative;
        overflow: hidden;
        flex-shrink: 0;
    }

    .skeleton-hero-info {
        display: flex;
        flex-direction: column;
        justify-content: flex-end;
        gap: var(--spacing-md);
        flex: 1;
        min-width: 0;
    }

    .skeleton-badge {
        width: 60px;
        height: 14px;
        border-radius: var(--radius-sm);
    }

    .skeleton-title {
        width: 50%;
        max-width: 350px;
        height: 40px;
        border-radius: var(--radius-sm);
    }

    .skeleton-meta {
        width: 35%;
        max-width: 240px;
        height: 18px;
        border-radius: var(--radius-sm);
    }

    .skeleton-actions {
        display: flex;
        gap: var(--spacing-md);
        margin-top: var(--spacing-sm);
    }

    .skeleton-btn {
        width: 110px;
        height: 40px;
        border-radius: var(--radius-full);
    }

    .skeleton-tabs {
        display: flex;
        gap: var(--spacing-md);
        padding: var(--spacing-md);
        border-bottom: 1px solid var(--border-color);
    }

    .skeleton-tab {
        width: 80px;
        height: 24px;
        border-radius: var(--radius-sm);
    }

    .skeleton-cards-grid {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(180px, 1fr));
        gap: var(--spacing-lg);
        padding: var(--spacing-lg);
        overflow-y: auto;
        flex: 1;
    }

    .shimmer-box {
        position: relative;
        overflow: hidden;
        background: rgba(255, 255, 255, 0.05);
    }

    .shimmer-box::after,
    .skeleton-avatar-box .shimmer-wave {
        content: "";
        position: absolute;
        inset: 0;
        transform: translateX(-100%);
        background: linear-gradient(
            90deg,
            transparent 0%,
            rgba(255, 255, 255, 0.04) 30%,
            rgba(255, 255, 255, 0.12) 50%,
            rgba(255, 255, 255, 0.04) 70%,
            transparent 100%
        );
        animation: skeleton-shimmer 1.8s cubic-bezier(0.4, 0, 0.2, 1) infinite;
    }

    @keyframes skeleton-shimmer {
        0% { transform: translateX(-100%); }
        100% { transform: translateX(100%); }
    }

    .artist-header {
        position: relative;
    }

    .artist-avatar {
        width: 200px;
        height: 200px;
        border-radius: var(--radius-full);
        background: linear-gradient(
            135deg,
            var(--accent-primary) 0%,
            #1a1a1a 100%
        );
        display: flex;
        align-items: center;
        justify-content: center;
        flex-shrink: 0;
        box-shadow: var(--shadow-lg);
    }

    .artist-initial {
        font-size: 4rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
    }

    .artist-picture {
        width: 100%;
        height: 100%;
        object-fit: cover;
        border-radius: var(--radius-full);
    }

    .artist-info {
        display: flex;
        flex-direction: column;
        justify-content: flex-end;
        align-items: flex-start;
        min-width: 0;
        flex: 1;
    }

    .artist-type {
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-semibold);
        text-transform: uppercase;
        color: var(--text-primary);
    }

    .artist-name {
        font-size: 3rem;
        font-weight: var(--font-weight-bold);
        line-height: 1.1;
        margin: var(--spacing-sm) 0;
        color: var(--text-primary);
    }

    .artist-meta {
        display: flex;
        flex-direction: row;
        flex-wrap: wrap;
        align-items: center;
        gap: var(--spacing-sm);
        font-size: var(--font-size-base);
        color: var(--text-secondary);
        margin-bottom: var(--spacing-lg);
    }

    .separator {
        color: var(--text-subdued);
    }

    .artist-actions {
        display: flex;
        gap: var(--spacing-md);
    }

    .play-all-btn {
        font-size: var(--font-size-md);
        padding: var(--spacing-sm) var(--spacing-xl);
    }

    .tabs {
        display: flex;
        gap: var(--spacing-md);
        padding: 0 var(--spacing-md);
        border-bottom: 1px solid var(--border-color);
        background: var(--bg-base);
        position: sticky;
        top: 56px;
        z-index: calc(var(--z-sticky, 100) - 1);
        flex-shrink: 0;
    }

    .tab {
        padding: var(--spacing-md);
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-semibold);
        color: var(--text-secondary);
        border-bottom: 2px solid transparent;
        margin-bottom: -1px;
        transition: all var(--transition-fast);
    }

    .tab:hover {
        color: var(--text-primary);
    }

    .tab.active {
        color: var(--text-primary);
        border-bottom-color: var(--accent-primary);
    }

    .artist-content {
        flex: 1 0 auto;
    }

    .btn-secondary {
        background-color: transparent;
        border: 1px solid var(--border-color);
        color: var(--text-primary);
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
        display: flex;
        align-items: center;
        gap: var(--spacing-sm);
        transition: all var(--transition-fast);
        padding: var(--spacing-sm) var(--spacing-xl);
        border-radius: var(--radius-full);
        font-size: var(--font-size-md);
    }

    .btn-secondary:hover:not(:disabled) {
        border-color: var(--text-primary);
        transform: scale(1.05);
    }

    .btn-secondary:disabled {
        opacity: 0.7;
        cursor: not-allowed;
    }

    .spinner-sm {
        width: 16px;
        height: 16px;
        border: 2px solid var(--bg-highlight);
        border-top-color: var(--text-primary);
        border-radius: 50%;
        animation: spin 1s linear infinite;
    }

    /* ── About / MusicBrainz panel ── */
    .about-panel {
        padding: var(--spacing-lg);
        display: flex;
        flex-direction: column;
        gap: var(--spacing-lg);
    }

    .about-loading {
        display: flex;
        align-items: center;
        gap: var(--spacing-md);
        color: var(--text-secondary);
        padding: var(--spacing-xl) 0;
    }

    .about-section {
        display: flex;
        flex-direction: column;
        gap: var(--spacing-sm);
    }

    .about-heading {
        font-size: 0.7rem;
        font-weight: var(--font-weight-bold);
        text-transform: uppercase;
        letter-spacing: 2px;
        color: var(--text-subdued);
        margin: 0;
    }

    .genre-pills {
        display: flex;
        flex-wrap: wrap;
        gap: var(--spacing-sm);
    }

    .genre-pill {
        background: rgba(var(--accent-primary-rgb, 30 215 96) / 0.12);
        border: 1px solid rgba(var(--accent-primary-rgb, 30 215 96) / 0.3);
        color: var(--accent-primary);
        padding: var(--spacing-xs) var(--spacing-md);
        border-radius: var(--radius-full);
        font-size: 0.8rem;
        font-weight: var(--font-weight-semibold);
    }

    .about-bio {
        font-size: 0.9rem;
        line-height: 1.7;
        color: var(--text-secondary);
        margin: 0;
    }

    .wiki-link {
        display: inline-flex;
        align-items: center;
        gap: var(--spacing-xs);
        font-size: 0.8rem;
        font-weight: var(--font-weight-semibold);
        color: var(--text-secondary);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-full);
        padding: var(--spacing-xs) var(--spacing-md);
        width: fit-content;
        text-decoration: none;
        transition: all var(--transition-fast);
    }

    .wiki-link:hover {
        color: var(--text-primary);
        border-color: var(--text-primary);
    }

    .about-disambiguation {
        font-size: 0.8rem;
        color: var(--text-subdued);
        font-style: italic;
        margin: 0;
    }

    .mb-attribution {
        font-size: 0.65rem;
        color: var(--text-subdued);
        text-transform: uppercase;
        letter-spacing: 1px;
        opacity: 0.5;
        margin: 0;
    }

    .about-empty-sm {
        font-size: 0.8rem;
        color: var(--text-subdued);
        margin: 0;
    }

    /* ── Similar artists ── */
    .similar-list {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(140px, 1fr));
        gap: var(--spacing-sm);
    }

    .artist-initial-sm {
        position: absolute;
        inset: 0;
        display: flex;
        align-items: center;
        justify-content: center;
        font-size: 2rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        background: var(--bg-highlight);
    }

    .in-library-dot {
        color: var(--accent-primary);
        font-size: 1.2rem;
        line-height: 1;
        flex-shrink: 0;
    }

    /* ── What the library lacks ── */
    .outside {
        padding: 0 var(--spacing-md) var(--spacing-lg);
    }

    .outside.only {
        padding-top: var(--spacing-md);
    }

    .outside-title {
        font-size: var(--font-size-lg);
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        margin: var(--spacing-lg) 0 var(--spacing-sm);
    }

    .outside-more {
        display: block;
        margin: var(--spacing-md) auto 0;
        background: var(--bg-highlight);
        color: var(--text-secondary);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-full);
        padding: var(--spacing-sm) var(--spacing-lg);
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
    }

    /* ── Mobile ── */
    :global(html.layout-mobile) .sticky-action-bar {
        padding-top: var(--safe-area-top, 0px);
        height: calc(56px + var(--safe-area-top, 0px));
        margin-bottom: calc(-56px - var(--safe-area-top, 0px));
    }

    :global(html.layout-mobile) .artist-header {
        flex-direction: column;
        align-items: stretch;
        text-align: left;
        padding: calc(56px + var(--safe-area-top, 0px) + var(--spacing-xs)) var(--spacing-md) var(--spacing-sm);
        gap: var(--spacing-md);
    }

    .artist-header {
        -webkit-touch-callout: none;
    }

    :global(html.layout-mobile) .skeleton-cards-grid,
    :global(html.layout-mobile) .similar-list {
        grid-template-columns: repeat(2, minmax(0, 1fr));
        gap: var(--spacing-sm);
    }

    :global(html.layout-wide-mobile) .similar-list {
        grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    }

    :global(html.layout-mobile) .skeleton-cards-grid {
        padding: var(--spacing-md);
    }

    :global(html.layout-mobile) .artist-avatar {
        width: 112px;
        height: 112px;
        align-self: center;
    }

    :global(html.layout-mobile) .artist-initial {
        font-size: 2.25rem;
    }

    :global(html.layout-mobile) .artist-info {
        align-items: flex-start;
        width: 100%;
    }

    :global(html.layout-mobile) .artist-type {
        display: none;
    }

    :global(html.layout-mobile) .artist-name {
        font-size: 1.375rem;
        line-height: 1.2;
        word-break: break-word;
    }

    :global(html.layout-mobile) .artist-meta {
        flex-wrap: wrap;
        justify-content: flex-start;
        margin-bottom: var(--spacing-sm);
    }

    :global(html.layout-mobile) .artist-actions {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: var(--spacing-sm);
        width: 100%;
    }

    .mobile-action-left {
        display: flex;
        align-items: center;
        gap: 4px;
    }

    .mobile-icon-action {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
        border-radius: var(--radius-full);
        background: transparent;
        border: none;
        color: var(--text-secondary);
        cursor: pointer;
        -webkit-tap-highlight-color: transparent;
    }

    .mobile-icon-action:disabled {
        opacity: 0.4;
        cursor: not-allowed;
    }

    .mobile-icon-action:active:not(:disabled) {
        background: var(--surface-subtle-hover);
        color: var(--text-primary);
    }

    .mobile-icon-action.liked {
        color: var(--accent-primary);
    }

    .mobile-fab-play {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        width: 48px;
        height: 48px;
        min-width: 48px;
        min-height: 48px;
        border-radius: var(--radius-full);
        background: var(--accent-primary);
        color: var(--text-on-accent, #000000);
        border: none;
        cursor: pointer;
        box-shadow: var(--shadow-md);
        flex-shrink: 0;
    }

    .mobile-fab-play:disabled {
        opacity: 0.45;
        cursor: not-allowed;
    }

    .mobile-fab-play:active:not(:disabled) {
        transform: scale(0.95);
    }

    :global(html.layout-mobile) .tabs {
        top: calc(56px + var(--safe-area-top, 0px));
        overflow-x: auto;
        -webkit-overflow-scrolling: touch;
        justify-content: flex-start;
        gap: 4px;
        padding: 0 var(--spacing-md);
        border-bottom: 1px solid var(--border-subtle);
        scrollbar-width: none;
    }

    :global(html.layout-mobile) .tabs::-webkit-scrollbar {
        display: none;
    }

    :global(html.layout-mobile) .artist-content {
        padding-bottom: calc(var(--bottom-chrome-inset, 0px) + var(--safe-area-bottom, 0px));
    }

    :global(html.layout-mobile) .about-panel {
        padding: var(--spacing-md);
    }

    :global(html.layout-mobile) .tab {
        position: relative;
        min-height: 44px;
        height: 44px;
        padding: 0 12px;
        white-space: nowrap;
        flex-shrink: 0;
    }

    :global(html.layout-mobile) .sticky-play-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
    }

    :global(html.layout-mobile) .wiki-link {
        min-height: 44px;
        display: inline-flex;
        align-items: center;
    }
</style>
