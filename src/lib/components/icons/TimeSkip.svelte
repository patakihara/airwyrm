<script lang="ts">
  /** An arrow round the number of seconds a skip moves by. */
  export let size: number = 24;
  export let strokeWidth: number = 2;
  export let forward = false;
  export let fill: string = 'none';
  let className: string = '';
  export { className as class };
</script>

<svg
  xmlns="http://www.w3.org/2000/svg"
  width={size}
  height={size}
  viewBox="0 0 24 24"
  {fill}
  stroke="currentColor"
  stroke-width={strokeWidth}
  stroke-linecap="round"
  stroke-linejoin="round"
  class={className}
  aria-hidden="true"
>
  {#if forward}
    <path d="M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8" />
    <path d="M21 3v5h-5" />
    <path stroke-width="1.5" d="M7.4 11.6l1.5-1v5.6" />
    <path stroke-width="1.5" d="M14.8 10.6h-2.9l-.3 2.4a1.75 1.75 0 1 1-.2 2.7" />
  {:else}
    <path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8" />
    <path d="M3 3v5h5" />
    <path stroke-width="1.5" d="M8.4 10.6h3l-1.7 2.1a1.75 1.75 0 1 1-1.5 2.7" />
    <rect stroke-width="1.5" x="13.8" y="10.6" width="3.4" height="5.6" rx="1.7" />
  {/if}
</svg>
