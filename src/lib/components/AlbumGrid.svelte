<script lang="ts">
    import { _ } from "svelte-i18n";
    import { counted } from "$lib/i18n/counted";
    import type { Album } from "$lib/api/tauri";
    import { goToAlbumDetail, goToArtistDetail, goToSettings, activeHeroKey } from "$lib/stores/view";
    import { isMobile } from "$lib/stores/mobile";
    import ArtistLinks from "./ArtistLinks.svelte";
    import {
        getAlbumCoverFromTracks,
        loadAllAlbums,
        loadMoreAlbums,
    } from "$lib/stores/library";
    import { contextMenu } from "$lib/stores/ui";
    import { getTracksByAlbum } from "$lib/api/tauri";
    import {
        playTracks,
        currentAlbumId,
        isPlaying,
        togglePlay,
    } from "$lib/stores/player";
    import VirtualizedGrid from "./Virtualizedgrid.svelte";
    import MediaCard from "./MediaCard.svelte";
    import { onDestroy } from "svelte";
    import { saveScroll, getScroll } from "$lib/stores/scrollMemory";
    import { pinnedItems, isPinned } from "$lib/stores/pinned";
    import { buildAlbumContextMenu } from "$lib/menus/contextMenus";
    import Icon from "$lib/components/Icon.svelte";
    import LibraryHeader from "$lib/components/LibraryHeader.svelte";
    import { AS_IT_IS, byText, inOrder, setSort, sorts } from "$lib/stores/librarySort";

    let currentScrollTop = getScroll("albums");

    onDestroy(() => {
        saveScroll("albums", currentScrollTop);
    });

    export let albums: Album[] = [];
    export let externalScroll: boolean = false;
    export let disableLoadMore: boolean = false;
    export let disablePinSorting: boolean = false;
    export let getCoverUrl: ((album: Album) => string | null) | undefined = undefined;
    export let onAlbumClick: ((album: Album, e: MouseEvent) => void) | undefined = undefined;
    export let onAlbumPlay: ((album: Album) => void) | undefined = undefined;
    export let onAlbumContextMenu: ((album: Album, e: MouseEvent) => void) | undefined = undefined;
    export let onArtistClick: ((artistName: string) => void) | undefined = undefined;

    // Playback state
    $: playingAlbumId = $currentAlbumId;
    $: playing = $isPlaying;
    $: pausedAlbumId = !playing ? playingAlbumId : null;

    $: sort = $sorts.albums ?? AS_IT_IS;
    $: if (sort.id !== null && !externalScroll && !disableLoadMore && albums.length > 0) void loadAllAlbums();
    $: choices = [
        { id: "name", label: $_("trackList.sortTitleAZ", { default: "Name (A-Z)" }) },
        { id: "name-desc", label: $_("trackList.sortTitleZA", { default: "Name (Z-A)" }) },
        { id: "artist", label: $_("trackList.artist", { default: "Artist" }) },
    ];
    const byName = byText<Album>((album) => album.name);
    const byArtist = byText<Album>((album) => album.artist);

    // Sorting/Pinning logic
    $: sortedAlbums = (() => {
        const list = inOrder(albums, externalScroll ? AS_IT_IS : sort, (album) => album.id, {
            name: byName,
            "name-desc": (a, b) => byName(b, a),
            artist: (a, b) => byArtist(a, b) || byName(a, b),
        });
        if (disablePinSorting) return list;
        return list.sort((a, b) => {
            const aPinned = isPinned("album", a.id, $pinnedItems);
            const bPinned = isPinned("album", b.id, $pinnedItems);
            if (aPinned && !bPinned) return -1;
            if (!aPinned && bPinned) return 1;
            return 0;
        });
    })();

    // Image error cache
    let failedImages = new Set<string>();
    const MAX_FAILED_IMAGES = 200;

    function handleImageError(e: Event) {
        const img = e.target as HTMLImageElement;
        if (failedImages.size >= MAX_FAILED_IMAGES) {
            const toKeep = Array.from(failedImages).slice(
                -MAX_FAILED_IMAGES / 2,
            );
            failedImages.clear();
            toKeep.forEach((s) => failedImages.add(s));
        }
        failedImages.add(img.src);
        failedImages = failedImages;
    }

    // Playback
    async function playAlbum(album: Album) {
        if (onAlbumPlay) {
            onAlbumPlay(album);
            return;
        }
        if (pausedAlbumId === album.id) {
            togglePlay();
            return;
        }
        if (playingAlbumId === album.id && playing) return;
        try {
            const tracks = await getTracksByAlbum(album.id);
            if (tracks.length > 0) {
                playTracks(tracks, 0, {
                    type: "album",
                    albumId: album.id,
                    displayName: album.name,
                });
            }
        } catch (err) {
            console.error("Failed to load tracks for album:", err);
        }
    }

    // Navigation
    function handleAlbumClick(album: Album, e: MouseEvent) {
        if ((e.target as HTMLElement).closest("[data-mediacard-play]")) return;
        if (onAlbumClick) {
            onAlbumClick(album, e);
            return;
        }
        goToAlbumDetail(album.id);
    }

    function handleAlbumContextMenu(album: Album, e: MouseEvent) {
        if (onAlbumContextMenu) {
            onAlbumContextMenu(album, e);
            return;
        }
        contextMenu.set({
            visible: true,
            x: e.clientX,
            y: e.clientY,
            items: buildAlbumContextMenu({
                album,
                showPlay: true,
                showDelete: true,
                onPlay: playAlbum,
                t: $_,
            }),
        });
    }

    async function handleLoadMore(): Promise<boolean> {
        if (disableLoadMore) return false;
        return await loadMoreAlbums();
    }

    $: emptyState = {
        icon: "disc",
        title: $_("album.noAlbumsFound"),
        description: $_("album.emptyHint"),
        actionLabel: $_("settings.addFolder", { default: "Add Music Folder" }),
        onAction: () => goToSettings(),
    };
</script>

{#if !externalScroll && albums.length > 0}
    <LibraryHeader count={$counted(albums.length, "sidebar.albums")} {choices} {sort} onSort={(sort) => setSort("albums", sort)} />
{/if}

<VirtualizedGrid
    items={sortedAlbums}
    {externalScroll}
    bind:currentScrollTop
    initialScrollTop={currentScrollTop}
    onItemClick={handleAlbumClick}
    onItemContextMenu={handleAlbumContextMenu}
    onLoadMore={handleLoadMore}
    emptyStateConfig={emptyState}
    let:item={album}
>
    {@const cover = getCoverUrl ? getCoverUrl(album) : getAlbumCoverFromTracks(album.id)}
    {@const isNowPlaying = playingAlbumId === album.id && playing}
    {@const isPaused = pausedAlbumId === album.id}

    <MediaCard
        {isNowPlaying}
        {isPaused}
        isPinned={!disablePinSorting && isPinned("album", album.id, $pinnedItems)}
        coverTransitionName={$activeHeroKey === `album:${album.id}` ? "active-hero-art" : ""}
        playTooltip={$_("common.playAlbum")}
        resumeTooltip={$_("common.resumeAlbum")}
        pauseTooltip={$_("common.pause")}
        ariaLabel={album.name}
        primaryText={album.name}
        on:play={() => playAlbum(album)}
        on:pause={togglePlay}
    >
        <svelte:fragment slot="secondary" let:isActive>
            {#if $isMobile}
                <span class="text-inner">{album.artist || $_("common.unknownArtist")}</span>
            {:else}
                <ArtistLinks
                    artist={album.artist || $_("common.unknownArtist")}
                    artists={album.artists}
                    chipClass="text-inner secondary-link"
                    marquee
                    marqueeTrigger="external"
                    marqueeActive={isActive}
                    resetKey={album.id}
                    on:select={(e) => {
                        if (onArtistClick) onArtistClick(e.detail);
                        else goToArtistDetail(e.detail);
                    }}
                />
            {/if}
        </svelte:fragment>
        <svelte:fragment slot="cover">
            {#if cover && !failedImages.has(cover)}
                <img
                    src={cover}
                    alt={album.name}
                    loading="lazy"
                    decoding="async"
                    on:error={handleImageError}
                />
            {:else}
                <div class="placeholder">
                    <Icon name="disc" size={48} />
                </div>
            {/if}
        </svelte:fragment>
    </MediaCard>
</VirtualizedGrid>

<style>
    .placeholder {
        width: 100%;
        height: 100%;
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
        background: linear-gradient(
            135deg,
            var(--bg-surface) 0%,
            var(--bg-highlight) 100%
        );
    }
</style>
