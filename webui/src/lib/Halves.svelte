<script lang="ts">
  import { t } from "./i18n.svelte";
  let { right = $bindable(false) }: {right:boolean} = $props();
</script>

<div class="halves">
  <button aria-pressed={!right} onclick={() => right = false}>{t("first-half")}</button>
  <button aria-pressed={right} onclick={() => right = true}>{t("second-half")}</button>
</div>
