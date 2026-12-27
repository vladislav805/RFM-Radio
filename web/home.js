const menu = document.querySelector('.menu');

if (menu) {
    document.addEventListener('click', (event) => {
        if (!menu.contains(event.target) || event.target.closest('a')) {
            menu.open = false;
        }
    });

    menu.addEventListener('keydown', (event) => {
        if (event.key === 'Escape' && menu.open) {
            menu.open = false;
            menu.querySelector('summary').focus();
        }
    });
}

const triggers = document.querySelectorAll('.capture__trigger');

if (triggers.length > 0 && typeof HTMLDialogElement !== 'undefined') {
    const dialog = document.createElement('dialog');
    dialog.className = 'lightbox';
    dialog.innerHTML =
        '<div class="lightbox__panel">' +
        '<button type="button" class="lightbox__close" aria-label="Close">×</button>' +
        '<img class="lightbox__img" alt="">' +
        '<p class="lightbox__caption"></p>' +
        '</div>';
    document.body.appendChild(dialog);

    const imgEl = dialog.querySelector('.lightbox__img');
    const captionEl = dialog.querySelector('.lightbox__caption');
    const closeBtn = dialog.querySelector('.lightbox__close');

    const closeLightbox = () => dialog.close();
    closeBtn.addEventListener('click', closeLightbox);
    dialog.addEventListener('click', (event) => {
        if (event.target === dialog) {
            closeLightbox();
        }
    });

    for (const trigger of triggers) {
        trigger.addEventListener('click', () => {
            const img = trigger.querySelector('img');
            if (!img) {
                return;
            }

            const figure = trigger.closest('figure');
            const figcaption = figure ? figure.querySelector('figcaption') : null;

            imgEl.src = img.currentSrc || img.src;
            imgEl.alt = img.alt;
            captionEl.textContent = figcaption ? figcaption.textContent : img.alt;
            dialog.showModal();
        });
    }
}
