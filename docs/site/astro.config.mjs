// @ts-check
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';

// English at the root and Spanish under /es/, with the same routes: a page and
// its translation are files with the same name. The app counts on both home
// pages (crates/lytra-term/src/docs.rs).
export default defineConfig({
	integrations: [
		starlight({
			title: 'Lytra Term',
			description: 'Documentation of Lytra Term, a fast and very light terminal.',
			logo: { src: './src/assets/lytra-term.svg' },
			locales: {
				root: { label: 'English', lang: 'en' },
				es: { label: 'Español', lang: 'es' },
			},
			customCss: ['./src/styles/lytra.css'],
			sidebar: [
				{ label: 'Start here', translations: { es: 'Empezar' }, items: ['getting-started', 'usage'] },
				{ label: 'Make it yours', translations: { es: 'Personalizar' }, items: ['configuration', 'themes', 'shells'] },
				{ label: 'Reference', translations: { es: 'Referencia' }, items: ['shortcuts', 'command-line'] },
			],
		}),
	],
});
