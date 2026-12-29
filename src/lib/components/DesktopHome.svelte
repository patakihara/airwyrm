<script lang="ts">
    import { onMount } from "svelte";
    import { formatDuration, type Track, type Album, type Playlist, getPlaylistTracks, getTracksByAlbum } from "$lib/api/tauri";
    import {
        addAndScanMusicFolder,
        rescanLibraryFromHome,
    } from "$lib/stores/homeLibraryActions";
    import ArtistLinks from "$lib/components/ArtistLinks.svelte";
    import {
        playTracks,
        currentAlbumId,
        currentTrack,
        currentTrackId,
        currentPlaylistId,
        isPlaying,
        togglePlay,
    } from "$lib/stores/player";
    import { contextMenu } from "$lib/stores/ui";
    import {
        tracks as libraryTracks,
        albums as libraryAlbums,
        playlists as libraryPlaylists,
        getAlbumCoverFromTracks,
        getTrackAlbumCover,
    } from "$lib/stores/library";
    import {
        topTracks,
        topAlbums,
        recentlyPlayed,
        continueListening,
        recentlyAddedAlbums,
        statsSummary,
        loadActivityData,
    } from "$lib/stores/activity";
    import { goToAlbumDetail, goToArtistDetail, goToPlaylistDetail, goToSubsonic, goToListenBrainz, activeHeroKey } from "$lib/stores/view";
    import { isStatsWrappedOpen } from "$lib/stores/ui";
    import { isScanning } from "$lib/stores/progressiveScan";
    import { subsonicConnected } from "$lib/stores/subsonic";
    import { appSettings } from "$lib/stores/settings";
    import MediaCard from "./MediaCard.svelte";
    import EmptyState from "./EmptyState.svelte";
    import { onDestroy } from "svelte";
    import { saveScroll, getScroll } from "$lib/stores/scrollMemory";
    import type { ChartData } from "$lib/api/audion-api";
    import {
        getCachedCharts,
        getHomeGreetingKey,
        dedupeRecentlyAddedAlbums,
    } from "$lib/stores/home";
    import { _, locale } from "svelte-i18n";
    import { pinnedItems } from "$lib/stores/pinned";
    import { playlistCovers } from "$lib/stores/playlistCovers";
    import { homeLayout } from "$lib/stores/homeLayout";
    import { buildAlbumContextMenu, buildTrackContextMenu, isTrackUnavailable } from "$lib/menus/contextMenus";
    import QuickPlayGrid from "./desktophome/QuickPlayGrid.svelte";
    import StatsWidget from "./desktophome/StatsWidget.svelte";
    import CustomizeMenu from "./desktophome/CustomizeMenu.svelte";
    import TopTracks from "./desktophome/TopTracks.svelte";
    import TopAlbums from "./desktophome/TopAlbums.svelte";
    import ChartsSection from "./desktophome/ChartsSection.svelte";
    import Icon from "$lib/components/Icon.svelte";
    import { refKey, session, startSignIn, type Card } from "$lib/auralis/api";
    import { playingKey } from "$lib/auralis/play";
    import { books, following, itemMenu, playCard, podcasts, underWay } from "$lib/auralis/spoken";
    import { actionIcon, actionWords, features, isFeatures, isSection, loadPicks, picks, shelfTitle, whyWords, type Shelf } from '$lib/auralis/picks';
    import { forgotten, inJumpBackIn, loadHome, madeHere, quick, tileIcon, tileWords, type Tile } from "$lib/auralis/home";
    import Cover from "$lib/auralis/Cover.svelte";
    import Features from "$lib/auralis/Features.svelte";
    import HomeNotice from '$lib/auralis/HomeNotice.svelte';
    import NewMark from '$lib/auralis/NewMark.svelte';
    import OtherQueue from '$lib/auralis/OtherQueue.svelte';
    import { resumable } from '$lib/auralis/resume';
    import SongRows from '$lib/auralis/SongRows.svelte';
    import TopPlayed from '$lib/auralis/TopPlayed.svelte';
    import { loadTop } from '$lib/auralis/top';
    import { goToAudiobooks, goToItem, goToMix, goToMixes, goToPodcasts } from "$lib/stores/view";
    import { loadMixes, mixMenu, mixOn, mixShelf, mixWords, toggleMix } from "$lib/auralis/mixes";
    import MixCover from "$lib/auralis/MixCover.svelte";

    let homeEl: HTMLDivElement;
    let scrollRestored = false;
    let currentScrollTop = 0;

    onDestroy(() => {
        saveScroll("home", currentScrollTop);
    });

    $: currentMonthName = new Intl.DateTimeFormat($locale || 'en', { month: 'long' }).format(new Date());

    $: greetingKey = getHomeGreetingKey();

    let showCustomizeMenu = false;

    let charts: ChartData[] = [];
    let loadingCharts = true;

    onMount(async () => {
        void loadPicks();
        void loadHome();
        void loadMixes();
        loadActivityData();
        const saved = getScroll("home");
        if (saved > 0 && homeEl) {
            homeEl.scrollTop = saved;
        }
        scrollRestored = true;
        try {
            charts = await getCachedCharts();
        } finally {
            loadingCharts = false;
        }
    });

    // Playback state
    $: playingAlbumId = $currentAlbumId;
    $: playingTrackId = $currentTrackId;
    $: playing = $isPlaying;
    $: pausedAlbumId = !playing ? playingAlbumId : null;
    $: pausedTrackId = !playing ? playingTrackId : null;

    // Derived lists
    $: displayAddedAlbums = dedupeRecentlyAddedAlbums($recentlyAddedAlbums, $quick.flatMap(({ album }) => album ?? []));
    // What was left long ago is in Jump Back In.
    $: begun = $underWay.filter(({ ref }) => !$inJumpBackIn.has(refKey(ref)));
    $: isLibraryEmpty = $libraryTracks.length === 0 && $libraryAlbums.length === 0 && !$session.signed_in;

    $: topTrackList = $topTracks.map((t) => t.track);

    // Pinned Items
    $: pinnedAlbums = $pinnedItems.albums
        .map(id => $libraryAlbums.find(a => a.id === id))
        .filter((a): a is Album => !!a);

    $: pinnedPlaylists = $pinnedItems.playlists
        .map(id => $libraryPlaylists.find(p => p.id === id))
        .filter((p): p is Playlist => !!p);

    $: pinnedItemsList = [
        ...pinnedAlbums.map(album => ({ type: 'album' as const, id: album.id, data: album })),
        ...pinnedPlaylists.map(playlist => ({ type: 'playlist' as const, id: playlist.id, data: playlist }))
    ];

    async function playPlaylist(playlist: Playlist) {
        if ($currentPlaylistId === playlist.id && $isPlaying) {
            togglePlay();
            return;
        }
        try {
            const tracks = await getPlaylistTracks(playlist.id);
            if (tracks.length > 0) {
                playTracks(tracks, 0, {
                    type: "playlist",
                    playlistId: playlist.id,
                    displayName: playlist.name,
                });
            }
        } catch (err) {
            console.error("Failed to play playlist:", err);
        }
    }

    function initialsFromName(name: string): string {
        if (!name) return "PL";
        const parts = name.trim().split(/\s+/);
        return (
            parts
                .slice(0, 2)
                .map((p) => p[0]?.toUpperCase() ?? "")
                .join("") || name.slice(0, 2).toUpperCase()
        );
    }

    function hashToColor(str: string): string {
        let h = 0;
        for (let i = 0; i < str.length; i++)
            h = (h << 5) - h + str.charCodeAt(i);
        return `hsl(${Math.abs(h) % 360} 30% 30%)`;
    }

    function generateSvgCover(name: string, size = 512): string {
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
        return (
            $playlistCovers?.[playlist.id] ??
            playlist.cover_url ??
            generateSvgCover(playlist.name || "Playlist", 512)
        );
    }

    // Quick-play card: play button clicks play the album,
    // clicks anywhere else on the card navigate to album detail.
    async function playAlbum(album: Album) {
        if (playingAlbumId === album.id) {
            togglePlay();
            return;
        }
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
            console.error("Failed to play album:", err);
        }
    }

    function playTile({ album, card, here, open }: Tile) {
        if (album) void playAlbum(album);
        else if (here) togglePlay();
        else if (card) void playCard(card);
        else open();
    }

    function tileMenu({ album, card }: Tile, e: MouseEvent) {
        if (album) return albumContextMenu(album, e);
        e.preventDefault();
        if (card) contextMenu.set({ visible: true, x: e.clientX, y: e.clientY, items: itemMenu(card, $_) });
    }

    function playRecentTrack(track: Track, index: number) {
        playTracks($recentlyPlayed, index);
    }

    function playContinueListeningTrack(track: Track, index: number) {
        playTracks($continueListening, index);
    }

    function playTopTrack(track: Track, index: number) {
        playTracks(topTrackList, index);
    }


    // Interaction helpers
    function handleContainerClick(e: MouseEvent, callback: () => void) {
        if (
            (e.target as HTMLElement).closest(".link") ||
            (e.target as HTMLElement).closest("button")
        )
            return;
        callback();
    }

    function handleKeyActivate(e: KeyboardEvent, action: () => void) {
        if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            action();
        }
    }

    async function handleAddFolder() {
        await addAndScanMusicFolder($_);
    }

    async function handleRescan() {
        await rescanLibraryFromHome($_);
    }

    function albumContextMenu(album: Album, e: MouseEvent) {
        e.preventDefault();
        contextMenu.set({
            visible: true,
            x: e.clientX,
            y: e.clientY,
            items: buildAlbumContextMenu({
                album,
                showPlay: true,
                showGoToArtist: true,
                showPin: false,
                onPlay: playAlbum,
                t: $_,
            }),
        });
    }

    function trackContextMenu(
        track: Track,
        index: number,
        trackList: Track[],
        e: MouseEvent,
    ) {
        e.preventDefault();
        contextMenu.set({
            visible: true,
            x: e.clientX,
            y: e.clientY,
            items: buildTrackContextMenu({
                track,
                trackIndex: index,
                sortedTracks: trackList,
                isUnavailable: isTrackUnavailable(track),
                variant: "home",
                t: $_,
            }),
        });
    }
</script>

<!-- Books, podcasts and episodes, in the same cards as albums -->
{#snippet itemCard(card: Card)}
    {@const key = refKey(card.ref)}
    {@const here = $playingKey === key}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
        class="carousel-card-wrapper"
        role="listitem"
        on:contextmenu|preventDefault={(e) =>
            contextMenu.set({ visible: true, x: e.clientX, y: e.clientY, items: itemMenu(card, $_) })}
    >
        <MediaCard
            isNowPlaying={here && playing}
            isPaused={here && !playing}
            playTooltip={$_('common.play')}
            resumeTooltip={$_('common.resume')}
            pauseTooltip={$_('common.pause')}
            primaryText={card.title}
            secondaryText={card.sub ?? ''}
            ariaLabel={card.title}
            on:play={() => void (here ? togglePlay() : playCard(card))}
            on:pause={togglePlay}
            on:click={() => goToItem(key)}
        >
            <svelte:fragment slot="cover"><Cover art={card.art} kind={card.kind} progress={card.progress} /></svelte:fragment>
        </MediaCard>
    </div>
{/snippet}

{#snippet cardShelf(title: string, cards: Card[], all?: () => void)}
    {#if cards.length > 0}
        <section class="home-section">
            <div class="section-title-row">
                <h2 class="section-title">{title}</h2>
                {#if all}
                    <button type="button" class="section-link" on:click={all}>{$_('home.viewAll')}</button>
                {/if}
            </div>
            <div class="carousel-row">
                {#each cards.slice(0, 16) as card (refKey(card.ref))}
                    {@render itemCard(card)}
                {/each}
            </div>
        </section>
    {/if}
{/snippet}

{#snippet mixesShelf()}
    {#if $mixShelf.length > 0}
        <section class="home-section">
            <div class="section-title-row">
                <h2 class="section-title">{$_('auralis.mixes')}</h2>
                <button type="button" class="section-link" on:click={goToMixes}>{$_('home.viewAll')}</button>
            </div>
            <div class="carousel-row">
                {#each $mixShelf.slice(0, 16) as mix (mix.id)}
                    {@const here = $mixOn === mix.id}
                    <!-- svelte-ignore a11y_no_static_element_interactions -->
                    <div
                        class="carousel-card-wrapper"
                        role="listitem"
                        on:contextmenu|preventDefault={(e) =>
                            contextMenu.set({ visible: true, x: e.clientX, y: e.clientY, items: mixMenu(mix, $_) })}
                    >
                        <MediaCard
                            isNowPlaying={here && playing}
                            isPaused={here && !playing}
                            playTooltip={$_('common.play')}
                            resumeTooltip={$_('common.resume')}
                            pauseTooltip={$_('common.pause')}
                            primaryText={mix.name}
                            secondaryText={mixWords(mix, $_)}
                            ariaLabel={mix.name}
                            on:play={() => (mix.count > 0 ? toggleMix(mix.id, $_) : goToMix(mix.id))}
                            on:pause={togglePlay}
                            on:click={() => goToMix(mix.id)}
                        >
                            <svelte:fragment slot="cover"><MixCover covers={mix.covers} /></svelte:fragment>
                        </MediaCard>
                    </div>
                {/each}
            </div>
        </section>
    {/if}
{/snippet}

<!-- Albums, books and podcasts together -->
{#snippet tileShelf(title: string, tiles: Tile[])}
    {#if tiles.length > 0}
        <section class="home-section">
            <h2 class="section-title">{title}</h2>
            <div class="carousel-row">
                {#each tiles as tile (tile.key)}
                    {@const art = tile.album && getAlbumCoverFromTracks(tile.album.id)}
                    <!-- svelte-ignore a11y_no_static_element_interactions -->
                    <div class="carousel-card-wrapper" role="listitem" on:contextmenu={(e) => tileMenu(tile, e)}>
                        <MediaCard
                            isNowPlaying={tile.here && playing}
                            isPaused={tile.here && !playing}
                            playIcon={tileIcon(tile, false)}
                            playTooltip={tileWords(tile, false, $_)}
                            resumeTooltip={$_('common.resume')}
                            pauseTooltip={$_('common.pause')}
                            primaryText={tile.title}
                            secondaryText={tile.sub ?? $_(`auralis.${tile.kind === 'show' ? 'podcast' : tile.kind === 'book' ? 'audiobook' : 'album'}`)}
                            ariaLabel={tile.title}
                            on:play={() => playTile(tile)}
                            on:pause={togglePlay}
                            on:click={tile.open}
                        >
                            <svelte:fragment slot="cover">
                                {#if art}
                                    <img src={art} alt="" loading="lazy" decoding="async" />
                                {:else}
                                    <Cover art={tile.art} kind={tile.kind} progress={tile.progress} />
                                {/if}
                            </svelte:fragment>
                        </MediaCard>
                    </div>
                {/each}
            </div>
        </section>
    {/if}
{/snippet}

<!-- A song or a book of the library’s plays, another book or a podcast is asked for -->
{#snippet pickShelf(shelf: Shelf)}
    <section class="home-section">
        <h2 class="section-title">{#if !shelf.picks.some((pick) => pick.own)}<NewMark />{/if}{shelfTitle(shelf, $_)}</h2>
        {#if shelf.songs}
            <SongRows songs={shelf.songs} columns />
        {:else}
        <div class="carousel-row">
            {#each shelf.picks as pick (pick.key)}
                {@const here = $playingKey === pick.key || $currentTrack?.external_id === pick.key}
                <div class="carousel-card-wrapper" role="listitem">
                    <MediaCard
                        isNowPlaying={here && playing}
                        isPaused={here && !playing}
                        playIcon={actionIcon(pick)}
                        playTooltip={actionWords(pick, $_)}
                        resumeTooltip={$_('common.resume')}
                        pauseTooltip={$_('common.pause')}
                        primaryText={pick.title}
                        secondaryText={pick.sub}
                        ariaLabel={pick.title}
                        on:play={() => void (here ? togglePlay() : pick.go())}
                        on:pause={togglePlay}
                        on:click={() => pick.open()}
                    >
                        <svelte:fragment slot="cover"><Cover art={pick.art} kind={pick.kind} />{#if !pick.own}<NewMark corner />{/if}</svelte:fragment>
                        <svelte:fragment slot="extra-info">
                            {#if pick.status}
                                <span class="pick-note status" role="status">{pick.status}</span>
                            {:else if !shelf.because}
                                <span class="pick-note" title={whyWords(pick.why, $_)}>{whyWords(pick.why, $_)}</span>
                            {/if}
                        </svelte:fragment>
                    </MediaCard>
                </div>
            {/each}
        </div>
        {/if}
    </section>
{/snippet}

<svelte:document
    on:visibilitychange={() => {
        if (document.hidden) return;
        void loadPicks();
        void loadTop();
        void loadHome();
    }}
/>

<div
    class="desktop-home"
    bind:this={homeEl}
    style="visibility: {scrollRestored || getScroll('home') === 0
        ? 'visible'
        : 'hidden'};"
    on:scroll={(e) => {
        currentScrollTop = (e.target as HTMLElement).scrollTop;
    }}
>
    <!-- Greeting -->
    <header class="home-header">
        <h1 class="greeting">{$_(`home.${greetingKey}`)}</h1>
        <div class="home-header-actions">
            <button
                class="customize-home-btn"
                disabled={$isScanning}
                on:click={handleAddFolder}
                aria-label={$_('sidebar.addMusicFolder')}
            >
                <Icon name="folder" size={18} />
                <span>{$_('sidebar.addMusicFolder')}</span>
            </button>
            {#if !isLibraryEmpty}
                <button
                    class="customize-home-btn"
                    disabled={$isScanning}
                    on:click={handleRescan}
                    aria-label={$_('settings.rescan', { default: 'Rescan' })}
                >
                    <Icon name="refresh" size={16} className={$isScanning ? 'home-spin-icon' : ''} />
                    <span>{$isScanning ? $_('common.scanning') : $_('settings.rescan', { default: 'Rescan' })}</span>
                </button>
            {/if}
            <button
                class="recap-launch-btn"
                on:click={() => isStatsWrappedOpen.set(true)}
                aria-label={$_('home.recap', { values: { month: currentMonthName } })}
            >
                <Icon name="star" size={18} />
                <span>{$_('home.recap', { values: { month: currentMonthName } })}</span>
            </button>
            <button
                class="customize-home-btn"
                on:click={() => showCustomizeMenu = !showCustomizeMenu}
                aria-label="Customize Home Layout"
            >
                <Icon name="sliders" size={18} />
                <span>{$_('home.customize')}</span>
            </button>
        </div>
    </header>

    {#if showCustomizeMenu}
        <CustomizeMenu on:close={() => showCustomizeMenu = false} />
    {/if}

    {#if isLibraryEmpty && pinnedItemsList.length === 0}
        {#if $isScanning}
            <div class="empty-home-scanning">
                <span class="empty-scan-spinner"></span>
                <span>{$_('common.scanningMusic')}</span>
            </div>
        {:else}
            <EmptyState
                icon="folder"
                title={$_('home.welcomeTitle')}
                description={$_('auralis.welcome')}
                actionLabel={$_('auralis.signInTitle')}
                onAction={startSignIn}
                secondaryLabel={$_('sidebar.addMusicFolder')}
                onSecondary={handleAddFolder}
            />
        {/if}
    {:else}
        {#if $subsonicConnected || ($appSettings.listenBrainzEnabled && $appSettings.listenBrainzTokenSet)}
            <div class="quick-access-chips">
                {#if $subsonicConnected}
                    <button class="quick-chip" on:click={goToSubsonic}>
                        <Icon name="radio" size={16} />
                        <span>{$_('sidebar.subsonic', { default: 'Subsonic' })}</span>
                    </button>
                {/if}
                {#if $appSettings.listenBrainzEnabled && $appSettings.listenBrainzTokenSet}
                    <button class="quick-chip" on:click={goToListenBrainz}>
                        <Icon name="sparkles" size={16} />
                        <span>{$_('sidebar.recommendations')}</span>
                    </button>
                {/if}
            </div>
        {/if}

    <HomeNotice />
    {#if $resumable}<OtherQueue waiting={$resumable} card />{/if}
    {#each $homeLayout as section (section.id)}
        {#if section.visible}
            {#if section.id === 'stats'}
                {#if $statsSummary && $statsSummary.total_plays > 0}
                    <StatsWidget statsSummary={$statsSummary} />
                {/if}
            {:else if section.id === 'pinned'}
                <!-- Pinned Items -->
                {#if pinnedItemsList.length > 0}
                    <section class="home-section">
                        <h2 class="section-title">{$_('home.pinned')}</h2>
                        <div class="carousel-row">
                            {#each pinnedItemsList as item}
                                {@const isAlbum = item.type === 'album'}
                                {@const isNowPlaying = isAlbum
                                    ? playingAlbumId === item.id && playing
                                    : $currentPlaylistId === item.id && playing}
                                {@const isPaused = isAlbum
                                    ? pausedAlbumId === item.id
                                    : $currentPlaylistId === item.id && !playing}
                                <div class="carousel-card-wrapper" role="listitem">
                                    <MediaCard
                                        {isNowPlaying}
                                        {isPaused}
                                        isPinned={true}
                                        coverTransitionName={$activeHeroKey === (isAlbum ? `album:${item.id}` : `playlist:${item.id}`) ? "active-hero-art" : ""}
                                        playTooltip={isAlbum ? $_('common.playAlbum') : $_('common.playPlaylist')}
                                        resumeTooltip={isAlbum ? $_('common.resumeAlbum') : $_('common.resumePlaylist')}
                                        pauseTooltip={$_('common.pause')}
                                        primaryText={item.data.name}
                                        ariaLabel={item.data.name}
                                        on:play={() => isAlbum ? playAlbum(item.data) : playPlaylist(item.data)}
                                        on:pause={togglePlay}
                                        on:click={() => isAlbum ? goToAlbumDetail(item.id) : goToPlaylistDetail(item.id, item.data.name)}
                                    >
                                        <svelte:fragment slot="secondary" let:isActive>
                                            {#if isAlbum}
                                                <ArtistLinks
                                                    artist={item.data.artist || $_('common.unknownArtist')}
                                                    artists={item.data.artists}
                                                    chipClass="text-inner secondary-link"
                                                    marquee
                                                    marqueeTrigger="external"
                                                    marqueeActive={isActive}
                                                    resetKey={item.id}
                                                    on:select={(e) => goToArtistDetail(e.detail)}
                                                />
                                            {:else}
                                                {$_('common.playlist')}
                                            {/if}
                                        </svelte:fragment>
                                        <svelte:fragment slot="cover">
                                            {#if isAlbum}
                                                {#if getAlbumCoverFromTracks(item.id)}
                                                    <img
                                                        src={getAlbumCoverFromTracks(item.id)}
                                                        alt={item.data.name}
                                                        loading="lazy"
                                                        decoding="async"
                                                    />
                                                {:else}
                                                    <div class="cover-placeholder">
                                                        <Icon name="disc" size={24} />
                                                    </div>
                                                {/if}
                                            {:else}
                                                <img
                                                    src={getPlaylistCover(item.data)}
                                                    alt={item.data.name}
                                                    loading="lazy"
                                                    decoding="async"
                                                />
                                            {/if}
                                        </svelte:fragment>
                                    </MediaCard>
                                </div>
                            {/each}
                        </div>
                    </section>
                {/if}
            {:else if section.id === 'quickplay'}
                <QuickPlayGrid tiles={$quick} {playing} play={playTile} menu={tileMenu} />
            {:else if section.id === 'recent'}
                <!-- Recently Played -->
                {#if $forgotten}
                    {@render tileShelf($_('home.jumpBackIn'), $forgotten)}
                {:else if $madeHere && $recentlyPlayed.length > 0}
                    <section class="home-section">
                        <h2 class="section-title">{$_('home.jumpBackIn')}</h2>
                        <div class="carousel-row">
                            {#each $recentlyPlayed.slice(0, 10) as track, i}
                                {@const isNowPlaying =
                                    playingTrackId === track.id && playing}
                                {@const isPaused = pausedTrackId === track.id}
                                <div
                                    class="carousel-card-wrapper"
                                    role="listitem"
                                    on:contextmenu={(e) =>
                                        trackContextMenu(
                                            track,
                                            i,
                                            $recentlyPlayed.slice(0, 10),
                                            e,
                                        )}
                                >
                                    <MediaCard
                                        {isNowPlaying}
                                        {isPaused}
                                        playTooltip={$_('common.play')}
                                        resumeTooltip={$_('common.resume')}
                                        pauseTooltip={$_('common.pause')}
                                        primaryText={track.title || $_('common.unknown')}
                                        ariaLabel={track.title || $_('common.unknown')}
                                        on:play={() => playRecentTrack(track, i)}
                                        on:pause={togglePlay}
                                    >
                                        <svelte:fragment slot="secondary" let:isActive>
                                            <ArtistLinks
                                                artist={track.artist || $_('common.unknown')}
                                                artists={track.artists}
                                                chipClass="text-inner secondary-link"
                                                marquee
                                                marqueeTrigger="external"
                                                marqueeActive={isActive}
                                                resetKey={track.id}
                                                on:select={(e) => goToArtistDetail(e.detail)}
                                            />
                                        </svelte:fragment>
                                        <svelte:fragment slot="cover">
                                            {#if getTrackAlbumCover(track.id)}
                                                <img
                                                    src={getTrackAlbumCover(track.id)}
                                                    alt={track.title}
                                                    loading="lazy"
                                                    decoding="async"
                                                />
                                            {:else}
                                                <div class="cover-placeholder">
                                                    <Icon name="music" size={24} />
                                                </div>
                                            {/if}
                                        </svelte:fragment>
                                    </MediaCard>
                                </div>
                            {/each}
                        </div>
                    </section>
                {/if}
            {:else if section.id === 'continue'}
                <!-- Continue Listening -->
                {#if begun.length > 0 || $continueListening.length > 0}
                    <section class="home-section">
                        <h2 class="section-title">{$_('home.continueListening')}</h2>
                        <div class="carousel-row">
                            {#each begun as card (refKey(card.ref))}
                                {@render itemCard(card)}
                            {/each}
                            {#each $continueListening.slice(0, 10) as track, i}
                                {@const isNowPlaying = playingTrackId === track.id && playing}
                                {@const isPaused = pausedTrackId === track.id}
                                <div
                                    class="carousel-card-wrapper"
                                    role="listitem"
                                    on:contextmenu={(e) =>
                                        trackContextMenu(
                                            track,
                                            i,
                                            $continueListening.slice(0, 10),
                                            e,
                                        )}
                                >
                                    <MediaCard
                                        {isNowPlaying}
                                        {isPaused}
                                        playTooltip={$_('common.play')}
                                        resumeTooltip={$_('common.resume')}
                                        pauseTooltip={$_('common.pause')}
                                        primaryText={track.album || $_('common.unknownAlbum')}
                                        secondaryText={track.title || $_('common.unknownTrack')}
                                        ariaLabel={track.album || "Unknown Album"}
                                        on:play={() => playContinueListeningTrack(track, i)}
                                        on:pause={togglePlay}
                                        on:click={() => track.album_id && goToAlbumDetail(track.album_id)}
                                    >
                                        <svelte:fragment slot="cover">
                                            {#if getTrackAlbumCover(track.id)}
                                                <img
                                                    src={getTrackAlbumCover(track.id)}
                                                    alt={track.album}
                                                    loading="lazy"
                                                    decoding="async"
                                                />
                                            {:else}
                                                <div class="cover-placeholder">
                                                    <Icon name="music" size={24} />
                                                </div>
                                            {/if}
                                        </svelte:fragment>
                                    </MediaCard>
                                </div>
                            {/each}
                        </div>
                    </section>
                {/if}
            {:else if section.id === 'upNext'}
                {@render cardShelf($_('auralis.upNext'), $following)}
            {:else if isFeatures(section.id)}
                <Features books={$features[section.id]} />
            {:else if isSection(section.id)}
                {#each $picks.filter((shelf) => shelf.section === section.id) as shelf (shelf.key)}
                    {@render pickShelf(shelf)}
                {/each}
            {:else if section.id === 'mixes'}
                {@render mixesShelf()}
            {:else if section.id === 'audiobooks'}
                {@render cardShelf($_('auralis.audiobooks'), $books ?? [], goToAudiobooks)}
            {:else if section.id === 'podcasts'}
                {@render cardShelf($_('auralis.podcasts'), $podcasts ?? [], goToPodcasts)}
            {:else if section.id === 'added'}
                <!-- Recently Added Albums -->
                {#if displayAddedAlbums.length > 0}
                    <section class="home-section">
                        <h2 class="section-title">{$_('home.recentlyAdded')}</h2>
                        <div class="carousel-row">
                            {#each displayAddedAlbums.slice(0, 10) as album}
                                {@const isNowPlaying = playingAlbumId === album.id && playing}
                                {@const isPaused = pausedAlbumId === album.id}
                                <div class="carousel-card-wrapper" role="listitem">
                                    <MediaCard
                                        {isNowPlaying}
                                        {isPaused}
                                        playTooltip={$_('common.play')}
                                        resumeTooltip={$_('common.resume')}
                                        pauseTooltip={$_('common.pause')}
                                        primaryText={album.name}
                                        ariaLabel={album.name}
                                        on:play={() => playAlbum(album)}
                                        on:pause={togglePlay}
                                        on:click={() => goToAlbumDetail(album.id)}
                                    >
                                        <svelte:fragment slot="secondary" let:isActive>
                                            <ArtistLinks
                                                artist={album.artist || $_('common.unknownArtist')}
                                                artists={album.artists}
                                                chipClass="text-inner secondary-link"
                                                marquee
                                                marqueeTrigger="external"
                                                marqueeActive={isActive}
                                                resetKey={album.id}
                                                on:select={(e) => goToArtistDetail(e.detail)}
                                            />
                                        </svelte:fragment>
                                        <svelte:fragment slot="cover">
                                            {#if getAlbumCoverFromTracks(album.id)}
                                                <img
                                                    src={getAlbumCoverFromTracks(album.id)}
                                                    alt={album.name}
                                                    loading="lazy"
                                                    decoding="async"
                                                />
                                            {:else}
                                                <div class="cover-placeholder">
                                                    <Icon name="disc" size={24} />
                                                </div>
                                            {/if}
                                        </svelte:fragment>
                                    </MediaCard>
                                </div>
                            {/each}
                        </div>
                    </section>
                {/if}
            {:else if section.id === 'topTracks'}
                {#if $session.signed_in}
                    <TopPlayed what="songs" few={10} />
                {:else if $topTracks.length > 0}
                    <TopTracks
                        topTracks={$topTracks}
                        {playingTrackId}
                        {pausedTrackId}
                        {playing}
                    />
                {/if}
            {:else if section.id === 'topAlbums'}
                {#if $session.signed_in}
                    <TopPlayed what="albums" few={10} />
                {:else if $topAlbums.length > 0}
                    <TopAlbums
                        topAlbums={$topAlbums}
                        {playingAlbumId}
                        {pausedAlbumId}
                        {playing}
                    />
                {/if}
            {:else if section.id === 'charts'}
                {#if !loadingCharts && charts.length > 0}
                    <ChartsSection
                        {charts}
                        {playingTrackId}
                        {playing}
                    />
                {/if}
            {/if}
        {/if}
    {/each}
    {/if}
</div>

<style>
    .desktop-home {
        padding: 24px 32px;
        overflow-y: auto;
        overflow-x: hidden;
        height: 100%;
        display: flex;
        flex-direction: column;
        gap: 24px;
    }



    .home-header {
        display: flex;
        justify-content: space-between;
        align-items: center;
        margin-bottom: 8px;
    }

    .home-header-actions {
        display: flex;
        align-items: center;
        gap: 12px;
    }

    .greeting {
        font-size: 2rem;
        font-weight: 800;
        color: var(--text-primary);
        letter-spacing: -0.02em;
    }

    .recap-launch-btn, .customize-home-btn {
        display: flex;
        align-items: center;
        gap: 8px;
        background: rgba(255, 255, 255, 0.08);
        border: 1px solid rgba(255, 255, 255, 0.1);
        padding: 8px 16px;
        border-radius: 20px;
        color: var(--text-primary);
        font-size: var(--font-size-base);
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
        transition: all 0.2s ease;
    }

    .recap-launch-btn:hover, .customize-home-btn:hover {
        background: rgba(255, 255, 255, 0.12);
        transform: translateY(-1px);
        border-color: var(--accent-primary);
    }

    .recap-launch-btn :global(svg), .customize-home-btn :global(svg) {
        color: var(--accent-primary);
    }

    :global(.home-spin-icon) {
        animation: homeSpin 0.85s linear infinite;
    }

    .recap-launch-btn:disabled, .customize-home-btn:disabled {
        opacity: 0.55;
        cursor: wait;
    }





    /* ── Quick Play Grid ── */


    /* Section */
    .home-section {
        margin-bottom: 32px;
    }

    .section-title {
        font-size: 1.4rem;
        font-weight: var(--font-weight-bold);
        color: var(--text-primary);
        margin: 0 0 16px 0;
    }

    .section-title-row {
        display: flex;
        align-items: center;
        justify-content: space-between;
        margin-bottom: 16px;
    }

    .section-title-row .section-title {
        margin: 0;
    }

    .pick-note {
        display: -webkit-box;
        -webkit-box-orient: vertical;
        -webkit-line-clamp: 2;
        line-clamp: 2;
        overflow: hidden;
        margin-top: 4px;
        color: var(--text-subdued);
        font-size: var(--font-size-xs);
        line-height: 1.3;
    }

    .pick-note.status {
        color: var(--accent-primary);
    }

    .section-link {
        min-height: 32px;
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

    /* Carousel Row */
    .carousel-row {
        display: flex;
        gap: 16px;
        overflow-x: auto;
        overscroll-behavior-x: contain;
        padding-bottom: 8px;
        scrollbar-width: thin;
        scrollbar-color: rgba(255, 255, 255, 0.2) transparent;
    }

    .carousel-row::-webkit-scrollbar {
        height: 6px;
    }
    .carousel-row::-webkit-scrollbar-track {
        background: transparent;
        border-radius: 3px;
    }
    .carousel-row::-webkit-scrollbar-thumb {
        background: rgba(255, 255, 255, 0.2);
        border-radius: 3px;
    }
    .carousel-row::-webkit-scrollbar-thumb:hover {
        background: rgba(255, 255, 255, 0.35);
    }

    .carousel-card-wrapper {
        width: 160px;
        flex-shrink: 0;
    }

    .cover-placeholder {
        width: 100%;
        height: 100%;
        background: var(--surface-elevated, rgba(255, 255, 255, 0.06));
        display: flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
    }

    .quick-access-chips {
        display: flex;
        flex-wrap: wrap;
        gap: 8px;
    }

    .quick-chip {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        height: 36px;
        padding: 0 14px;
        border-radius: var(--radius-full);
        background: var(--bg-elevated);
        border: 1px solid var(--border-color);
        color: var(--text-primary);
        font-size: var(--font-size-sm);
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
        transition: background-color 0.15s ease, border-color 0.15s ease;
    }

    .quick-chip:hover {
        background: var(--bg-highlight);
        border-color: var(--accent-primary);
    }

    .empty-home-scanning {
        display: flex;
        align-items: center;
        justify-content: center;
        gap: 12px;
        min-height: 240px;
        color: var(--accent-primary);
        font-weight: var(--font-weight-medium);
    }

    .empty-scan-spinner {
        width: 22px;
        height: 22px;
        border: 2.5px solid color-mix(in srgb, var(--accent-primary), transparent 70%);
        border-top-color: var(--accent-primary);
        border-radius: 50%;
        animation: homeSpin 0.8s linear infinite;
    }

    @keyframes homeSpin {
        to { transform: rotate(360deg); }
    }
</style>