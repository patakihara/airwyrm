<script lang="ts">
    import { _ } from "svelte-i18n";
    import { goToArtistDetail } from "$lib/stores/view";
    import { getAlbumCoverFromTracks } from "$lib/stores/library";
    import ArtistLinks from "$lib/components/ArtistLinks.svelte";
    import MarqueeText from "$lib/components/MarqueeText.svelte";
    import Icon from "$lib/components/Icon.svelte";
    import Cover from "$lib/auralis/Cover.svelte";
    import { tileIcon, tileWords, type Tile } from "$lib/auralis/home";

    export let tiles: Tile[] = [];
    export let playing: boolean;
    export let play: (tile: Tile) => void;
    export let menu: (tile: Tile, e: MouseEvent) => void;

    let marqueeActive: Record<string, boolean> = {};

    function handleQPMouseEnter(key: string) {
        marqueeActive = { ...marqueeActive, [key]: true };
    }

    function handleQPMouseLeave(key: string) {
        marqueeActive = { ...marqueeActive, [key]: false };
    }

    function handleKeyActivate(e: KeyboardEvent, action: () => void) {
        if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            action();
        }
    }
</script>

{#if tiles.length > 0}
    <section class="quick-play-section">
        <div class="quick-play-grid">
            {#each tiles as tile (tile.key)}
                {@const isNowPlaying = tile.here && playing}
                {@const isPaused = tile.here && !playing}
                {@const art = tile.album && getAlbumCoverFromTracks(tile.album.id)}
                <div
                    class="quick-play-card"
                    class:now-playing={isNowPlaying}
                    class:paused={isPaused}
                    role="button"
                    tabindex="0"
                    on:click={tile.open}
                    on:keydown={(e) => handleKeyActivate(e, tile.open)}
                    on:contextmenu={(e) => menu(tile, e)}
                    on:mouseenter={() => handleQPMouseEnter(tile.key)}
                    on:mouseleave={() => handleQPMouseLeave(tile.key)}
                >
                    <div
                        class="quick-play-art"
                        role="button"
                        tabindex="-1"
                        aria-label={tileWords(tile, playing, $_)}
                        on:click|stopPropagation={() => play(tile)}
                        on:keydown|stopPropagation={(e) => handleKeyActivate(e, () => play(tile))}
                    >
                        {#if art}
                            <img src={art} alt="" loading="lazy" decoding="async" />
                        {:else}
                            <Cover art={tile.art} kind={tile.kind} size={20} progress={tile.progress} />
                        {/if}
                        <div class="quick-play-hover-overlay" aria-hidden="true">
                            <Icon name={tileIcon(tile, playing)} size={18} />
                        </div>
                    </div>
                    <div class="quick-play-text" role="presentation">
                        <MarqueeText
                            trigger="external"
                            active={marqueeActive[tile.key]}
                            resetKey={tile.key}
                            containerClass="qp-text-track"
                        >
                            <span
                                class="quick-play-name"
                                class:accent={tile.here}
                                >{tile.title}</span
                            >
                        </MarqueeText>
                        {#if tile.album && (tile.album.artist || tile.album.artists?.length)}
                            <div class="qp-text-track">
                                <ArtistLinks
                                    artist={tile.album.artist}
                                    artists={tile.album.artists}
                                    chipClass="quick-play-artist"
                                    chipTitle={$_('contextMenu.goToArtist')}
                                    marquee
                                    marqueeTrigger="external"
                                    marqueeActive={marqueeActive[tile.key]}
                                    resetKey={tile.key}
                                    on:select={(e) => goToArtistDetail(e.detail)}
                                />
                            </div>
                        {:else if tile.sub}
                            <span class="quick-play-sub">{tile.sub}</span>
                        {/if}
                    </div>
                    {#if tile.here}
                        <div class="quick-play-eq" aria-hidden="true">
                            <span class="eq-bar" class:paused={isPaused}></span>
                            <span class="eq-bar" class:paused={isPaused}></span>
                            <span class="eq-bar" class:paused={isPaused}></span>
                        </div>
                    {/if}
                </div>
            {/each}
        </div>
    </section>
{/if}

<style>
    .quick-play-section { margin-bottom: 32px; }
    .quick-play-grid { display: grid; grid-template-columns: repeat(3, 1fr); gap: 8px; }
    .quick-play-card { display: flex; align-items: center; gap: 12px; background: var(--bg-elevated); border: none; border-radius: var(--radius-md); padding: 0; cursor: pointer; overflow: hidden; transition: background var(--transition-fast); text-align: left; }
    .quick-play-card:hover { background: var(--bg-surface); }
    .quick-play-card.now-playing, .quick-play-card.paused { background: var(--accent-subtle); }
    .quick-play-card.now-playing:hover, .quick-play-card.paused:hover { background: var(--accent-subtle); opacity: 0.95; }
    .quick-play-art { width: 56px; height: 56px; flex-shrink: 0; position: relative; cursor: pointer; border-radius: var(--radius-sm); overflow: hidden; }
    .quick-play-art img { width: 100%; height: 100%; object-fit: cover; display: block; }
    .quick-play-hover-overlay { position: absolute; inset: 0; display: flex; align-items: center; justify-content: center; opacity: 0; transition: opacity var(--transition-fast); background: rgba(0,0,0,0.35); color: white; pointer-events: none; filter: drop-shadow(0 1px 3px rgba(0,0,0,0.6)); }
    .quick-play-art:hover .quick-play-hover-overlay { opacity: 1; }
    .quick-play-text { display: flex; flex-direction: column; flex: 1; min-width: 0; gap: 2px; overflow: hidden; }
    :global(.qp-text-track) { display: flex; flex-direction: row; font-size: var(--font-size-xs); }
    .quick-play-name { font-size: 0.85rem; font-weight: var(--font-weight-semibold); color: var(--text-primary); white-space: nowrap; flex-shrink: 0; }
    .quick-play-name.accent { color: var(--accent-primary); }
    :global(.quick-play-artist) { font-size: var(--font-size-xs); color: var(--text-secondary); background: none; border: none; padding: 0; text-align: left; cursor: pointer; white-space: nowrap; flex-shrink: 0; font-family: inherit; }
    :global(.quick-play-artist:hover) { text-decoration: underline; color: var(--text-primary); }
    .quick-play-sub { overflow: hidden; font-size: var(--font-size-xs); color: var(--text-secondary); text-overflow: ellipsis; white-space: nowrap; }
    .quick-play-eq { display: flex; align-items: flex-end; gap: 3px; flex-shrink: 0; height: 20px; padding-right: 12px; }
    .eq-bar { width: 4px; background-color: var(--accent-primary); border-radius: 2px; animation: qp-equalizer 0.8s ease-in-out infinite; }
    .eq-bar.paused { animation-play-state: paused; height: 8px; background-color: var(--text-secondary); }
    .eq-bar:nth-child(2) { animation-delay: 0.2s; }
    .eq-bar:nth-child(3) { animation-delay: 0.4s; }
    @keyframes qp-equalizer { 0%,100% { height: 4px; } 50% { height: 18px; } }
</style>
