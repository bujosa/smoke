// Marea · Orkalio
// Coordenadas del dibujo en un lienzo de 1000 × 880.
view Marea() uses [ui] {
  state pausa: Bool = false
  state luz: String = "Ocaso"
  derived noche = luz == "Noche"
  derived alba = luz == "Alba"

  fn alternar() uses [ui] {
    pausa = !pausa
  }

  fn iluminar(momento: String) uses [ui] {
    luz = momento
  }

  render {
    Page(title: "Marea · Orkalio", theme: "ocean") {
      Column(gap: 20) {
        Row(justify: "between", compact: "keep") {
          Column(gap: 4) {
            Subheading("O R K A L I O")
            Motion(effect: "spring", amount: 16, duration: 820, paused: pausa) {
              Heading("Marea")
            }
          }
          Button(label: if pausa { "▶   Reanudar" } else { "Ⅱ   Pausar" }, on_click: alternar)
        }

        Scene(width: 1000, height: 880, alt: "Una orca salta frente al sol entre montañas y olas. {luz}.") {

          // Cielo y luz en el horizonte
          Shape(path: "M0 0H1000V565H0Z", fill: if noche { "#070E36" } else { if alba { "#226193" } else { "#30205F" } }, end: if noche { "#403A91" } else { if alba { "#9FE7DE" } else { "#FD6874" } })
          Shape(path: "M0 266Q307 347 626 286T1000 236V558H0Z", fill: if noche { "#242461" } else { if alba { "#61C8CA" } else { "#96528A" } }, end: if noche { "#B06ACC" } else { if alba { "#FFE8BE" } else { "#FFD06A" } })
          Shape(path: "M0 250Q199 367 411 332T1000 276V339Q784 327 554 375T0 332Z", fill: if noche { "#2F2F79" } else { if alba { "#67CBCE" } else { "#A05088" } }, opacity: 74)
          Shape(path: "M0 340Q334 413 660 361T1000 328V551H0Z", fill: if noche { "#493484" } else { if alba { "#75DAD2" } else { "#EE777E" } }, end: if noche { "#B971B2" } else { if alba { "#FFDD9C" } else { "#FFBD56" } })
          Shape(path: "M436 328a244 244 0 1 0 488 0a244 244 0 1 0 -488 0Z", fill: if noche { "#AEF7FB" } else { if alba { "#FFF9DF" } else { "#FFEECA" } }, opacity: 6)
          Shape(path: "M473 328a207 207 0 1 0 414 0a207 207 0 1 0 -414 0Z", fill: if noche { "#AEF7FB" } else { if alba { "#FFF9DF" } else { "#FFEECA" } }, opacity: 11)
          Motion(effect: "breathe", duration: 6300, amount: 5, paused: pausa) {
            Shape(path: "M502 328a178 178 0 1 0 356 0a178 178 0 1 0 -356 0Z", fill: if noche { "#AEF7FB" } else { if alba { "#FFF9DF" } else { "#FFEECA" } }, opacity: 14)
          }
          Shape(path: "M524 328a156 156 0 1 0 312 0a156 156 0 1 0 -312 0Z", fill: if noche { "#DFFFF8" } else { if alba { "#FFF3CC" } else { "#FFF6CB" } }, end: if noche { "#80D6ED" } else { if alba { "#FFE3AA" } else { "#FFCE82" } })

          // Dos constelaciones con tiempos independientes
          Motion(effect: "twinkle", duration: 2640, paused: pausa) {
            Shape(path: "M295 158l3 -3 3 3 -3 3ZM468 164l3 -3 3 3 -3 3ZM169 37l3 -3 3 3 -3 3ZM56 183l3 -3 3 3 -3 3ZM342 120l1 -1 1 1 -1 1ZM794 193l2 -2 2 2 -2 2ZM564 231l2 -2 2 2 -2 2ZM366 225l3 -3 3 3 -3 3ZM549 194l3 -3 3 3 -3 3ZM573 136l1 -1 1 1 -1 1ZM477 73l2 -2 2 2 -2 2ZM463 42l3 -3 3 3 -3 3ZM725 73l1 -1 1 1 -1 1ZM516 145l3 -3 3 3 -3 3ZM740 211l1 -1 1 1 -1 1ZM958 56l2 -2 2 2 -2 2ZM461 176l3 -3 3 3 -3 3ZM162 197l2 -2 2 2 -2 2ZM103 140l2 -2 2 2 -2 2ZM740 225l1 -1 1 1 -1 1ZM825 222l3 -3 3 3 -3 3ZM312 245l2 -2 2 2 -2 2ZM116 232l2 -2 2 2 -2 2ZM731 197l1 -1 1 1 -1 1Z", fill: "#FFFCE7", opacity: 82)
            Shape(path: "M271 66q1 15 13 16q-12 1 -13 16q-1 -15 -13 -16q12 -1 13 -16ZM509 108q1 8 7 9q-6 1 -7 9q-1 -8 -7 -9q6 -1 7 -9ZM931 84q1 6 6 7q-5 1 -6 7q-1 -6 -6 -7q5 -1 6 -7ZM53 256q1 6 6 7q-5 1 -6 7q-1 -6 -6 -7q5 -1 6 -7ZM798 129q1 7 6 8q-5 1 -6 8q-1 -7 -6 -8q5 -1 6 -8Z", fill: "#FFFFE3")
          }
          Motion(effect: "twinkle", duration: 3650, delay: 680, paused: pausa) {
            Shape(path: "M831 235l2 -2 2 2 -2 2ZM752 80l3 -3 3 3 -3 3ZM297 52l2 -2 2 2 -2 2ZM567 137l2 -2 2 2 -2 2ZM551 222l2 -2 2 2 -2 2ZM91 78l2 -2 2 2 -2 2ZM803 219l2 -2 2 2 -2 2ZM911 205l3 -3 3 3 -3 3ZM633 200l3 -3 3 3 -3 3ZM459 32l2 -2 2 2 -2 2ZM203 129l2 -2 2 2 -2 2ZM396 50l1 -1 1 1 -1 1ZM949 155l2 -2 2 2 -2 2ZM265 30l2 -2 2 2 -2 2ZM742 44l3 -3 3 3 -3 3ZM494 222l1 -1 1 1 -1 1ZM334 231l2 -2 2 2 -2 2ZM313 213l2 -2 2 2 -2 2ZM842 172l1 -1 1 1 -1 1ZM838 224l3 -3 3 3 -3 3ZM895 140l1 -1 1 1 -1 1ZM681 148l3 -3 3 3 -3 3ZM642 244l1 -1 1 1 -1 1ZM305 240l2 -2 2 2 -2 2Z", fill: "#FFFCE7", opacity: 82)
            Shape(path: "M111 131q1 11 10 12q-9 1 -10 12q-1 -11 -10 -12q9 -1 10 -12ZM687 71q1 7 6 8q-5 1 -6 8q-1 -7 -6 -8q5 -1 6 -8ZM861 206q1 13 11 14q-10 1 -11 14q-1 -13 -11 -14q10 -1 11 -14ZM434 212q1 6 6 7q-5 1 -6 7q-1 -6 -6 -7q5 -1 6 -7Z", fill: "#FFFFE3")
          }

          // Nubes finas y aves a contraluz
          Motion(effect: "drift", duration: 10800, amount: 26, paused: pausa) {
            Shape(path: "M-130 197Q44 215 91 247Q134 238 200 273Q261 297 380 307Q166 313 -130 270ZM-110 313Q77 342 238 341Q85 352 -110 344ZM713 268Q815 254 845 237Q875 218 913 221Q938 192 1055 175V232Q852 276 713 268Z", fill: if noche { "#A9A7EB" } else { if alba { "#D8F9DB" } else { "#FFB084" } }, opacity: 57)
            Shape(path: "M-110 230Q32 243 84 265Q135 264 204 285L285 300Q171 289 -110 248ZM833 231Q899 211 944 209L1044 179V208Z", fill: if noche { "#AEF7FB" } else { if alba { "#FFF9DF" } else { "#FFEECA" } }, opacity: 64)
            Shape(path: "M757 305Q808 303 842 291Q862 284 906 288Q946 275 1038 271V291Q941 303 757 305ZM-110 396Q146 406 195 420L-110 407Z", fill: if noche { "#AEF7FB" } else { if alba { "#FFF9DF" } else { "#FFEECA" } }, opacity: 58)
          }
          Motion(effect: "drift", duration: 9200, amount: -24, paused: pausa) {
            Shape(path: "M112 193Q130 189 145 201Q157 182 181 182Q158 189 146 208Q131 196 112 193ZM201 157Q211 154 222 161Q230 149 244 150Q231 154 223 167Q213 160 201 157ZM167 229Q179 226 187 233Q194 220 208 220L188 238Z", fill: "#1F2149")
          }

          // Costa, cumbres nevadas y lejanía
          Shape(path: "M0 349L48 380 74 368 149 414 179 400 229 432 242 429 340 493 504 465 568 436 651 461 766 380 817 411 908 338 963 386 1000 370V565H0Z", fill: if noche { "#524993" } else { if alba { "#5998AA" } else { "#B16183" } }, end: if noche { "#7C5EA5" } else { if alba { "#93C6CB" } else { "#FF9F72" } })
          Shape(path: "M663 452L766 380 815 411 784 403 770 414 755 394ZM805 421L908 338 972 394 929 374 940 391 897 363 875 390 873 376Z", fill: if noche { "#AEF7FB" } else { if alba { "#FFF9DF" } else { "#FFEECA" } }, opacity: 66)
          Shape(path: "M0 390L76 423 104 414 157 446 178 444 205 466 230 469 303 508 428 530 626 497 697 486 726 457 748 458 791 435 817 445 858 413 884 409 929 373 944 379 1000 346V564H0Z", fill: if noche { "#2B3475" } else { if alba { "#357A97" } else { "#714175" } }, end: if noche { "#585895" } else { if alba { "#76B3BA" } else { "#D47177" } })
          Shape(path: "M0 410Q50 443 81 445T172 488L294 527 372 562H0ZM1000 402L910 443 866 469 795 481 783 492 665 541 615 550H1000Z", fill: if noche { "#162855" } else { if alba { "#235C79" } else { "#3B3065" } }, end: if noche { "#373E72" } else { if alba { "#317395" } else { "#58427B" } })
          Shape(path: "M0 460L126 497 141 507 196 515 284 557H0ZM1000 457L954 462 916 490 865 497 860 511 813 518 757 552H1000Z", fill: "#111C46")

          // Mar y reflejo solar
          Shape(path: "M0 546H1000V880H0Z", fill: if noche { "#5755B9" } else { if alba { "#5EC3D3" } else { "#CB6F8E" } }, end: if noche { "#0C2652" } else { if alba { "#154E80" } else { "#292556" } })
          Shape(path: "M0 554Q155 569 353 561T699 561T1000 559V880H0Z", fill: if noche { "#284C94" } else { if alba { "#377F9A" } else { "#53498B" } }, end: if noche { "#071235" } else { if alba { "#0A294F" } else { "#131B4B" } })
          Shape(path: "M464 550L888 548 814 553 857 556 733 562 855 568 776 579 867 581 700 586 778 594 575 600 503 587 611 576 489 568 621 563Z", fill: if noche { "#AEF7FB" } else { if alba { "#FFF9DF" } else { "#FFEECA" } }, opacity: 75)
          Motion(effect: "twinkle", duration: 3600, paused: pausa) {
            Shape(path: "M623 602q18 -4 37 0q-22 3 -37 0ZM541 553q12 -2 24 0q-14 2 -24 0ZM714 589q29 -6 61 0q-37 5 -61 0ZM753 564q31 -7 65 0q-39 5 -65 0ZM729 576q20 -4 42 0q-25 3 -42 0ZM654 602q27 -6 56 0q-34 4 -56 0ZM711 557q19 -4 40 0q-24 3 -40 0ZM584 566q28 -6 59 0q-35 5 -59 0ZM666 563q31 -6 64 0q-38 5 -64 0ZM822 580q17 -4 35 0q-21 3 -35 0ZM780 584q34 -7 70 0q-42 6 -70 0ZM774 563q22 -5 46 0q-28 4 -46 0ZM817 610q19 -4 40 0q-24 3 -40 0ZM827 595q20 -4 41 0q-25 3 -41 0ZM699 580q6 -1 12 0q-7 1 -12 0ZM589 568q8 -2 16 0q-10 1 -16 0ZM566 592q20 -4 42 0q-25 3 -42 0ZM683 610q15 -3 32 0q-19 3 -32 0ZM550 602q30 -6 63 0q-38 5 -63 0ZM533 573q5 -1 11 0q-7 1 -11 0ZM703 606q18 -4 37 0q-22 3 -37 0ZM599 613q24 -5 49 0q-29 4 -49 0ZM812 603q32 -7 67 0q-40 5 -67 0ZM561 589q31 -7 65 0q-39 5 -65 0ZM725 605q18 -4 38 0q-23 3 -38 0ZM539 608q34 -7 71 0q-43 6 -71 0ZM775 603q33 -7 69 0q-41 6 -69 0ZM797 566q8 -2 17 0q-10 1 -17 0ZM633 591q14 -3 30 0q-18 2 -30 0ZM612 568q27 -6 57 0q-34 5 -57 0ZM759 562q30 -6 63 0q-38 5 -63 0ZM555 611q18 -4 37 0q-22 3 -37 0ZM793 583q12 -3 25 0q-15 2 -25 0ZM782 609q21 -4 43 0q-26 3 -43 0Z", fill: if noche { "#DFFFF8" } else { if alba { "#FFF3CC" } else { "#FFF6CB" } })
          }
          Motion(effect: "drift", duration: 4800, amount: -13, paused: pausa) {
            Shape(path: "M758 567q16 -3 34 0q-20 3 -34 0ZM859 606q5 -1 11 0q-7 1 -11 0ZM827 572q25 -5 53 0q-32 4 -53 0ZM356 585q39 -8 81 0q-49 6 -81 0ZM419 573q35 -7 73 0q-44 6 -73 0ZM37 564q41 -9 86 0q-52 7 -86 0ZM88 621q27 -6 57 0q-34 5 -57 0ZM468 581q31 -6 64 0q-38 5 -64 0ZM798 599q14 -3 30 0q-18 2 -30 0ZM33 566q17 -4 35 0q-21 3 -35 0ZM927 570q5 -1 10 0q-6 1 -10 0ZM800 604q25 -5 52 0q-31 4 -52 0ZM491 614q31 -7 65 0q-39 5 -65 0ZM548 618q24 -5 49 0q-29 4 -49 0ZM598 606q10 -2 20 0q-12 2 -20 0ZM538 574q36 -8 75 0q-45 6 -75 0ZM534 593q14 -3 29 0q-17 2 -29 0ZM505 562q31 -6 64 0q-38 5 -64 0ZM592 606q18 -4 38 0q-23 3 -38 0ZM561 607q34 -7 70 0q-42 6 -70 0ZM239 560q25 -5 52 0q-31 4 -52 0ZM493 613q19 -4 39 0q-23 3 -39 0ZM478 619q41 -9 85 0q-51 7 -85 0ZM561 570q35 -7 72 0q-43 6 -72 0ZM938 567q5 -1 10 0q-6 1 -10 0ZM117 582q42 -9 87 0q-52 7 -87 0ZM897 614q38 -8 80 0q-48 6 -80 0ZM617 579q36 -8 75 0q-45 6 -75 0ZM847 607q28 -6 58 0q-35 5 -58 0ZM799 575q24 -5 51 0q-31 4 -51 0ZM446 581q5 -1 11 0q-7 1 -11 0ZM477 620q13 -3 27 0q-16 2 -27 0ZM91 600q32 -7 67 0q-40 5 -67 0ZM761 567q21 -4 44 0q-26 4 -44 0ZM419 594q7 -1 14 0q-8 1 -14 0ZM666 562q19 -4 40 0q-24 3 -40 0ZM871 564q21 -4 43 0q-26 3 -43 0Z", fill: if noche { "#8CC8F5" } else { if alba { "#94F6E5" } else { "#F49899" } }, opacity: 79)
          }

          // El agua se separa detrás de la cola
          Motion(effect: "float", duration: 3700, amount: 8, paused: pausa) {
            Shape(path: "M63 635Q150 588 200 631Q159 558 90 544Q173 542 241 614Q223 544 167 508Q234 534 267 580Q266 500 348 435Q284 523 320 566Q361 489 413 490Q351 525 345 590Q420 536 478 546Q415 552 381 615Q536 576 587 618L397 688H135Z", fill: "#64DFEF", end: "#1E6EB1")
            Shape(path: "M102 549Q193 557 235 627Q163 564 102 549ZM179 515Q254 547 276 616Q243 550 179 515ZM305 609Q339 501 412 490Q349 521 305 609ZM336 624Q422 551 473 546Q363 593 336 624Z", fill: "#C5FCFF")
          }

          // Orca en el aire. El cuerpo rota sobre el centro de la escena.
          Motion(effect: "float", duration: 4400, amount: 31, paused: pausa) {
            Motion(effect: "sway", duration: 4400, amount: -6, paused: pausa) {
              Shape(path: "M282 562C265 523 205 484 155 494Q166 528 206 552Q227 566 271 575Q291 618 363 616Q359 574 315 554Z", fill: "#0D1632", end: "#030D21")
              Shape(path: "M162 495Q201 503 261 544Q230 498 162 495ZM300 563L357 610Q345 575 300 563Z", fill: "#294674")
              Shape(path: "M267 561C287 482 339 416 394 371C394 311 353 271 318 245Q308 235 328 234C388 233 451 264 479 319C552 279 638 255 707 267Q759 275 776 311Q782 329 760 347C713 394 642 422 565 435C462 453 378 475 299 575L274 583Z", fill: "#101535", end: "#040D21")
              Shape(path: "M272 555C292 480 340 424 405 369C403 314 366 274 323 239C390 242 438 281 464 328C509 302 573 280 651 271C567 296 526 328 474 374Q414 422 390 431Q312 479 272 555Z", fill: "#293A68", end: "#143053")
              Shape(path: "M319 240Q387 239 442 305Q384 248 342 256ZM404 369Q397 346 392 343Q400 341 426 358L373 404Z", fill: "#445889", opacity: 60)
              Shape(path: "M470 325Q586 251 707 267Q751 271 773 303Q740 277 690 279Q585 278 470 325Z", fill: if noche { "#AEF7FB" } else { if alba { "#FFF9DF" } else { "#FFEECA" } }, opacity: 84)
              Shape(path: "M404 365Q411 306 324 239Q395 284 404 365Z", fill: "#FCBFAE", opacity: 88)
              Shape(path: "M306 548C366 452 435 442 523 415C571 413 606 383 649 364C695 344 739 352 774 325Q732 399 565 435Q369 472 306 548Z", fill: "#FEFCE8", end: "#A6DFED")
              Shape(path: "M489 427C569 401 575 390 596 379Q564 416 556 432L467 454Q418 463 373 489Q416 448 489 427Z", fill: "#C5F1F6")
              Shape(path: "M585 337C604 307 640 295 683 298C668 318 618 344 585 337Z", fill: "#FFFEF2", end: "#CFF6F1")
              Shape(path: "M658 310L679 299Q637 299 608 318Q638 308 658 310Z", fill: "#FFFEF8")
              Shape(path: "M660 348Q674 336 691 341Q674 341 660 348Z", fill: "#7198BC")
              Shape(path: "M673 345a4 4 0 1 0 8 0a4 4 0 1 0 -8 0Z", fill: "#030A1C")
              Shape(path: "M676.4 344a1.6 1.6 0 1 0 3.2 0a1.6 1.6 0 1 0 -3.2 0Z", fill: "#FFF7EB")
              Shape(path: "M682 354Q748 342 767 322Q750 347 682 354Z", fill: "#657E9A")
              Shape(path: "M584 384C611 378 608 407 586 436C554 475 495 500 452 502Q436 499 449 482C478 436 531 394 584 384Z", fill: "#08142C", end: "#051028")
              Shape(path: "M450 487Q478 454 518 427T590 385Q567 381 511 415T450 487Z", fill: "#27496C")
              Shape(path: "M451 498Q552 477 600 415Q546 484 451 498Z", fill: "#62B4C8")
              Shape(path: "M598 430Q664 416 706 384Q681 440 598 430Z", fill: "#0E1C38")
            }
          }

          // La espuma y las gotas tienen su propio ritmo
          Motion(effect: "float", duration: 2900, amount: -10, paused: pausa) {
            Shape(path: "M38 575Q123 573 193 635Q163 582 116 571Q205 574 245 635Q234 606 206 578Q263 588 270 624Q312 531 387 511Q335 540 306 615Q332 586 412 580Q375 582 360 618Q444 575 545 585Q463 597 416 630L222 700Z", fill: "#DFFFF7", end: "#5BDAE7")
            Shape(path: "M143 595Q163 592 209 631Q183 603 143 595ZM276 642Q297 575 354 532Q293 565 276 642ZM350 639Q384 611 465 596Q432 597 350 639Z", fill: "#F8FFEF")
            Shape(path: "M394 592l3 -3 3 3 -3 3ZM231 500l2 -2 2 2 -2 2ZM338 497l5 -5 5 5 -5 5ZM169 554l3 -3 3 3 -3 3ZM316 599l4 -4 4 4 -4 4ZM387 510l3 -3 3 3 -3 3ZM419 632l5 -5 5 5 -5 5ZM396 620l2 -2 2 2 -2 2ZM132 557l2 -2 2 2 -2 2ZM375 504l5 -5 5 5 -5 5ZM302 583l3 -3 3 3 -3 3ZM212 556l2 -2 2 2 -2 2ZM175 516l4 -4 4 4 -4 4ZM176 640l4 -4 4 4 -4 4ZM293 548l1 -1 1 1 -1 1ZM351 549l3 -3 3 3 -3 3ZM354 529l1 -1 1 1 -1 1ZM391 511l4 -4 4 4 -4 4ZM186 515l1 -1 1 1 -1 1ZM343 544l2 -2 2 2 -2 2ZM194 640l4 -4 4 4 -4 4ZM384 611l2 -2 2 2 -2 2ZM343 508l1 -1 1 1 -1 1ZM390 549l3 -3 3 3 -3 3ZM286 627l5 -5 5 5 -5 5ZM247 609l3 -3 3 3 -3 3ZM244 501l2 -2 2 2 -2 2ZM341 600l1 -1 1 1 -1 1ZM412 504l2 -2 2 2 -2 2ZM254 545l3 -3 3 3 -3 3ZM160 548l4 -4 4 4 -4 4ZM204 530l2 -2 2 2 -2 2ZM416 608l3 -3 3 3 -3 3ZM202 511l2 -2 2 2 -2 2ZM248 506l2 -2 2 2 -2 2ZM149 580l1 -1 1 1 -1 1ZM297 500l5 -5 5 5 -5 5ZM408 524l3 -3 3 3 -3 3ZM302 588l4 -4 4 4 -4 4Z", fill: "#DBFFF6")
          }
          Motion(effect: "float", duration: 4100, amount: 18, paused: pausa) {
            Shape(path: "M255 525l1 -1 1 1 -1 1ZM369 448l2 -2 2 2 -2 2ZM302 482l2 -2 2 2 -2 2ZM281 467l1 -1 1 1 -1 1ZM415 466l2 -2 2 2 -2 2ZM225 501l2 -2 2 2 -2 2ZM188 468l2 -2 2 2 -2 2ZM417 471l3 -3 3 3 -3 3ZM220 487l2 -2 2 2 -2 2ZM420 573l4 -4 4 4 -4 4ZM275 503l3 -3 3 3 -3 3ZM257 574l4 -4 4 4 -4 4ZM182 501l2 -2 2 2 -2 2ZM125 526l2 -2 2 2 -2 2ZM272 605l2 -2 2 2 -2 2ZM309 446l1 -1 1 1 -1 1ZM290 566l2 -2 2 2 -2 2ZM108 592l3 -3 3 3 -3 3ZM352 486l2 -2 2 2 -2 2ZM149 493l3 -3 3 3 -3 3ZM293 479l2 -2 2 2 -2 2ZM196 477l2 -2 2 2 -2 2ZM301 577l2 -2 2 2 -2 2ZM109 472l1 -1 1 1 -1 1ZM269 455l1 -1 1 1 -1 1ZM140 553l4 -4 4 4 -4 4ZM225 445l1 -1 1 1 -1 1ZM401 483l1 -1 1 1 -1 1ZM418 602l1 -1 1 1 -1 1ZM426 444l2 -2 2 2 -2 2ZM444 440l4 -4 4 4 -4 4ZM231 581l3 -3 3 3 -3 3ZM330 475l3 -3 3 3 -3 3ZM423 489l1 -1 1 1 -1 1ZM408 600l2 -2 2 2 -2 2Z", fill: "#F8FFFB")
            Shape(path: "M114 515Q87 485 113 496Q128 510 130 530ZM366 544Q361 523 385 504Q395 499 385 516ZM464 537Q482 521 492 526Q491 536 464 537ZM198 475Q180 458 192 452Q206 452 198 475ZM446 487Q448 461 461 461Q467 466 446 487Z", fill: "#EDFFFF")
          }

          // Capas de oleaje en sentidos opuestos
          Motion(effect: "drift", duration: 5700, amount: -27, paused: pausa) {
            Shape(path: "M-90 592Q58 583 133 630T380 635Q539 563 637 605T872 613Q993 590 1100 594V930H-130Z", fill: if noche { "#258CCE" } else { if alba { "#35B8C5" } else { "#258FB7" } }, end: "#0B3368")
            Shape(path: "M-50 593Q45 575 137 632Q44 595 -50 600ZM379 635Q523 565 634 604Q524 583 379 635ZM658 617Q810 629 956 596Q855 634 658 617Z", fill: "#65E0E0")
            Shape(path: "M674 645q11 -2 22 0q-13 2 -22 0ZM578 650q16 -3 34 0q-20 3 -34 0ZM757 653q33 -7 68 0q-41 5 -68 0ZM933 670q8 -2 17 0q-10 1 -17 0ZM808 681q7 -2 15 0q-9 1 -15 0ZM313 653q25 -5 52 0q-31 4 -52 0ZM478 658q30 -6 63 0q-38 5 -63 0ZM1 641q22 -5 45 0q-27 4 -45 0ZM617 670q28 -6 58 0q-35 5 -58 0ZM899 667q35 -7 72 0q-43 6 -72 0ZM457 654q9 -2 18 0q-11 1 -18 0ZM220 688q19 -4 39 0q-23 3 -39 0ZM438 641q17 -4 35 0q-21 3 -35 0ZM164 692q9 -2 19 0q-11 2 -19 0ZM123 651q18 -4 37 0q-22 3 -37 0ZM630 663q10 -2 21 0q-13 2 -21 0ZM91 691q29 -6 60 0q-36 5 -60 0ZM72 678q19 -4 40 0q-24 3 -40 0ZM718 686q23 -5 47 0q-28 4 -47 0ZM604 683q20 -4 41 0q-25 3 -41 0ZM-13 661q27 -6 57 0q-34 5 -57 0ZM37 678q10 -2 20 0q-12 2 -20 0ZM68 651q16 -3 33 0q-20 3 -33 0ZM661 689q10 -2 20 0q-12 2 -20 0ZM48 664q18 -4 38 0q-23 3 -38 0ZM57 669q18 -4 37 0q-22 3 -37 0ZM800 668q36 -7 74 0q-44 6 -74 0ZM399 683q34 -7 70 0q-42 6 -70 0ZM430 648q14 -3 30 0q-18 2 -30 0ZM945 681q30 -6 62 0q-37 5 -62 0ZM-7 641q8 -2 17 0q-10 1 -17 0ZM185 691q33 -7 68 0q-41 5 -68 0Z", fill: "#8CDDF1", opacity: 49)
          }
          Motion(effect: "drift", duration: 3700, amount: 27, paused: pausa) {
            Shape(path: "M-130 649Q38 585 210 660T506 680C640 653 691 565 821 574Q776 581 764 601Q811 583 938 637L1090 616V930H-130Z", fill: if noche { "#164879" } else { if alba { "#0F789D" } else { "#195684" } }, end: "#091D45")
            Shape(path: "M472 686C631 655 699 556 834 571Q767 578 746 614Q803 576 970 648Q838 601 791 622Q734 648 682 663Q731 635 742 603C653 646 600 677 472 686Z", fill: "#43BFCC", end: "#165A88")
            Shape(path: "M563 666Q736 566 848 570Q796 580 774 595L785 581Q702 591 563 666ZM752 616Q791 588 883 620Q802 599 752 616Z", fill: "#C8FFF4")
            Shape(path: "M-110 645Q37 575 219 667Q20 597 -110 645Z", fill: "#75F9D7")
            Shape(path: "M680 697Q741 697 803 644Q786 667 737 696ZM400 714Q494 696 596 706Q476 700 400 714Z", fill: "#40A8C5")
          }
          Motion(effect: "drift", duration: 6900, amount: -32, paused: pausa) {
            Shape(path: "M-90 796Q104 814 325 733T686 731Q840 798 909 757T1160 678V930H-130Z", fill: "#0E4A79", end: "#051733")
            Shape(path: "M-20 798Q113 800 319 734Q165 809 -20 798ZM347 722Q536 652 706 740Q538 682 347 722Z", fill: "#1589A8")
            Shape(path: "M297 776q27 -6 56 0q-34 4 -56 0ZM896 776q15 -3 31 0q-19 2 -31 0ZM980 832q12 -3 25 0q-15 2 -25 0ZM638 832q25 -5 53 0q-32 4 -53 0ZM506 812q46 -10 96 0q-58 8 -96 0ZM213 772q13 -3 27 0q-16 2 -27 0ZM38 783q37 -8 78 0q-47 6 -78 0ZM44 789q12 -3 25 0q-15 2 -25 0ZM821 788q33 -7 69 0q-41 6 -69 0ZM285 821q33 -7 69 0q-41 6 -69 0ZM400 774q44 -9 92 0q-55 7 -92 0ZM72 779q40 -8 84 0q-50 7 -84 0ZM393 835q12 -3 25 0q-15 2 -25 0ZM402 809q15 -3 31 0q-19 2 -31 0ZM596 808q41 -9 86 0q-52 7 -86 0ZM402 816q19 -4 40 0q-24 3 -40 0ZM424 794q6 -1 13 0q-8 1 -13 0ZM22 807q44 -9 91 0q-55 7 -91 0ZM587 825q47 -10 98 0q-59 8 -98 0ZM707 771q23 -5 47 0q-28 4 -47 0ZM587 828q17 -4 35 0q-21 3 -35 0ZM180 823q34 -7 71 0q-43 6 -71 0ZM560 824q24 -5 51 0q-31 4 -51 0ZM425 782q23 -5 47 0q-28 4 -47 0ZM736 793q43 -9 90 0q-54 7 -90 0Z", fill: "#42B6BC", opacity: 40)
          }
          Shape(path: "M0 736Q105 838 355 816Q548 795 763 830Q930 757 1000 769V880H0Z", fill: "#0B2E59", end: "#06142F")
          Shape(path: "M0 762Q157 856 453 808Q165 869 0 784ZM679 851Q932 780 1000 803V834Q923 814 679 851Z", fill: "#145076")
          Motion(effect: "twinkle", duration: 2400, paused: pausa) {
            Shape(path: "M98 657q1 11 10 12q-9 1 -10 12q-1 -11 -10 -12q9 -1 10 -12ZM407 689q1 13 11 14q-10 1 -11 14q-1 -13 -11 -14q10 -1 11 -14ZM844 641q1 13 11 14q-10 1 -11 14q-1 -13 -11 -14q10 -1 11 -14ZM940 721q1 6 6 7q-5 1 -6 7q-1 -6 -6 -7q5 -1 6 -7ZM311 786q1 8 7 9q-6 1 -7 9q-1 -8 -7 -9q6 -1 7 -9ZM612 732q1 7 6 8q-5 1 -6 8q-1 -7 -6 -8q5 -1 6 -8ZM806 786q1 5 5 6q-4 1 -5 6q-1 -5 -5 -6q4 -1 5 -6ZM536 596q1 4 4 5q-3 1 -4 5q-1 -4 -4 -5q3 -1 4 -5Z", fill: "#D3FFF0")
          }
        }

        Tabs(items: ["Alba", "Ocaso", "Noche"], active: luz, on_change: iluminar)
      }
    }
  }
}

route "/" -> Marea
