# Comment fonctionne Rendez-vous ?

Trois amis veulent se retrouver dans un bar ce soir. Francis part de Ramonville, Sébastien de Montaudran et Paulette
de Balma, tous à vélo, ou tous en transports en commun. Où se retrouver sans que personne ne passe sa soirée dans les transports ?

Rendez-vous cherche le bar qui convient le mieux au groupe, en tenant compte du mode de transport de chacun, et en
propose trois. Découvrez dans cette page comment, et les étapes qu'il a fallu surmonter pour arriver là.

# Étape 1 : où est chacun ?

On commence par indiquer d'où part chaque participant, et comment il peut se déplacer (à pied, à vélo, en voiture, en
transports en commun, plusieurs choix possibles simultanés). On peut chercher deux sortes d'emplacements.

**Des lieux** : une entreprise, un bar, un stade, une boutique… Environ 17 400 lieux de l'agglomération, tirés
d'[OpenStreetMap](https://fr.wikipedia.org/wiki/OpenStreetMap), sont chargés dans le navigateur à l'ouverture de la
page (~490 Ko). La recherche se fait donc sur votre machine, sans aller-retour avec un serveur (meilleur pour l'intéractivité) : les suggestions
apparaissent dès la deuxième lettre.

![lieux](../assets/img/comment-ca-marche/kesako-recherche-lieu.webp)

**Des adresses**, proposées par l'[API](https://fr.wikipedia.org/wiki/Interface_de_programmation) de la
[Géoplateforme de l'IGN](https://geoservices.ign.fr/), l'institut qui fait les cartes officielles françaises. Chaque
suggestion arrive avec ses coordonnées (latitude, longitude) : c'est ce
[géocodage](https://fr.wikipedia.org/wiki/G%C3%A9ocodage) qui permet de passer d'une adresse à un point sur la carte, et
c'est ce point qui est envoyé au calcul.

![adresses](../assets/img/comment-ca-marche/kesako-recherche-adresse.webp)

Quelques sophistications pour que la recherche soit agréable :

- **les fautes de frappe passent** : une faute permise à partir de 4 lettres, deux à partir de 8, une inversion de deux
  lettres comptant pour une seule faute (c'est la
  [distance de Damerau-Levenshtein](https://fr.wikipedia.org/wiki/Distance_de_Damerau-Levenshtein)). « esquriol » trouve
  Esquirol. Un résultat sans faute passe toujours avant un résultat avec ;
- **les mots peuvent rester incomplets** : « jean jau » trouve la station Jean Jaurès, et la station de métro passe
  avant le coiffeur du même nom, même si le coiffeur est plus près ;
- **les abréviations courantes sont comprises** : « st cyp » donne Saint-Cyprien (marche aussi pour ste, av, bd, pl, r) ;
- **les anciens noms et les surnoms aussi**, quand OpenStreetMap les connaît : « gaumont wilson » trouve le Pathé
  Wilson, « tnt » le Théâtre de la Cité ;
- **sur ordinateur, on peut cliquer sur la carte** pour placer quelqu'un : on fait alors l'opération inverse, du point
  vers l'adresse ([géocodage inverse](https://fr.wikipedia.org/wiki/G%C3%A9ocodage)). Pas disponible sur téléphone, où le doigt
  n'est pas assez précis et la fonctionnalité n'aurait pas été ergonomique.

# Étape 2 : le calcul

## Qu'est-ce que le « meilleur » lieu ?

Le bar où la pinte est à 3 € ? Celui où le serveur est le plus sympa ? Le plus proche pour le groupe ?

Un programme répond mal aux deux premières questions. Google Maps donne bien une note sur 5, avec les prix et des avis, mais
c'est un service fermé et payant, et je tiens à ce que l'outil repose sur des données ouvertes. Ce sera donc au groupe
de trancher ces questions-là, l'outil s'occupant de la troisième.

Même « le plus proche pour le groupe » demande réflexion. On peut chercher le lieu qui minimise le temps total (ou, ce
qui revient au même, le temps moyen par personne). Mais imaginons deux bars : avec le premier, Francis met 10 min et Sébastien
30 min ; avec le second, chacun met 20 min. Le temps moyen est le même (20 min), et pourtant le second semble plus juste.

On propose donc d'utiliser un score qui mélange les deux : **(temps moyen + temps du plus long trajet) / 2**, le plus petit
possible. Il choisit un lieu bon pour le groupe sans trop pénaliser celui qui vient de loin. Il a aussi une propriété
rassurante : allonger le trajet de quelqu'un ne l'améliore jamais. Ce qui n'est d'ailleurs pas le cas de tous les scores
« raisonnables ». Avec comme score « moyenne + écart entre le plus long et le plus court trajet », on préférait (20, 30) min à
(10, 30) min, c'est-à-dire un lieu pire pour l'un et pas meilleur pour l'autre, au prétexte que les deux temps sont plus
proches.

Et le multimodal dans tout ça ? Pour chaque personne, on retient le plus rapide de ses modes : si Sébastien peut marcher ou
prendre le métro, son temps vers un bar est le meilleur des deux. Le temps compté est celui de porte à porte (marche
jusqu'à l'arrêt, attente, correspondances, et 5 min de pénalité pour se garer en voiture).

## Une vieille question

Chercher le point qui minimise la somme des distances à un ensemble de points, c'est un problème célèbre. Fermat l'a
posé pour trois points au XVIIᵉ siècle, Torricelli l'a résolu (c'est le
[point de Fermat](https://fr.wikipedia.org/wiki/Point_de_Fermat)), et Alfred Weber l'a généralisé en 1909 au
[problème de Weber](https://en.wikipedia.org/wiki/Weber_problem) : où construire une usine pour minimiser le transport
depuis ses fournisseurs et vers ses clients, chacun avec son poids. C'est un problème classique de la logistique et de
l'économie spatiale.

Pour trois points, il y a une construction à la règle et au compas ; pour quatre points formant un quadrilatère
convexe, c'est l'intersection des diagonales. Au-delà, pas de formule : on approche la solution, appelée
[médiane géométrique](https://en.wikipedia.org/wiki/Geometric_median), par un algorithme itératif, comme celui de
[Weiszfeld](https://en.wikipedia.org/wiki/Geometric_median#Computation) (1937), qui se rapproche du minimum à chaque
tour.

![geometric_median](../assets/img/comment-ca-marche/Geometric_median_example-svg.webp)
*La médiane géométrique (en jaune) des points bleu clair. Le point bleu foncé est le
[barycentre](https://fr.wikipedia.org/wiki/Barycentre), différent. (Crédit : Wikipédia en anglais)*

Notre score, lui, mélange la moyenne et le plus long trajet. La moyenne seule donne le problème de Weber ; le plus long
trajet seul donne le [plus petit cercle englobant](https://en.wikipedia.org/wiki/Smallest-circle_problem) (Sylvester,
1857). Les deux supposent la même chose, qui va nous poser problème.

## Le problème : en ville, la distance n'est pas le temps

En effet, ces problèmes sont posés dans un plan où la distance entre deux points est la distance à vol d'oiseau. En ville, le
temps de trajet n'a souvent pas grand-chose à voir avec elle.

En voiture, il vaut mieux faire un détour par le périphérique que traverser un lotissement plein de stops et de
priorités à droite (s'il n'y a pas de bouchons !).

Les réseaux de transports en commun sont souvent en étoile : les lignes de métro et de bus convergent vers quelques
points centraux. Aller vers le centre est rapide, passer d'une branche de l'étoile à une autre beaucoup moins. À
Toulouse :

- de Borderouge (terminus du métro B) à Jean Jaurès : 3,9 km ;
- de Balma-Gramont (terminus du métro A) à Jean Jaurès : 3,7 km ;
- entre les deux terminus : 2,8 km seulement.

Un mardi soir, en métro, il faut 14 min de Borderouge à Jean Jaurès et 12 min de Balma-Gramont à Jean Jaurès, mais
26 min d'un terminus à l'autre, pourtant plus proches, avec un changement à Jean Jaurès. Un bus qui traverse d'une
branche à l'autre fait un peu mieux (23 min), sans changer la leçon : la distance ne dit pas grand-chose du temps.

![Le métro de Toulouse](../assets/img/comment-ca-marche/kesako-metro-etoile.webp)

Cet effet n'est pas spécifique à la ville rose. À Lyon comme à Prague, toutes les correspondances entre lignes de métro sont au
centre :

![Le métro de Lyon](../assets/img/comment-ca-marche/kesako-etoile-lyon.webp)

![Le métro de Prague](../assets/img/comment-ca-marche/kesako-etoile-prague.webp)

Pour les marcheurs et les cyclistes, ce sont les obstacles qui déforment les temps : la Garonne et les canaux ne se
traversent qu'aux ponts. Du quai de la Daurade à la rive d'en face, il y a 400 m à vol d'oiseau, mais 920 m et 13 min
à pied par le pont Saint-Pierre. Exemple extrême : la péniche du Cri de la Mouette, sur le canal de Brienne, est à 73 m
de Friend's Café, sur l'autre rive… et à 9 min à pied.

![D'une rive à l'autre](../assets/img/comment-ca-marche/kesako-garonne.webp)

Et le multimodal complique encore : chacun vit dans sa propre géographie. Pour Francis à vélo, le centre est à un quart
d'heure ; pour Sébastien, tout ce qui est près d'une station de métro est « près », le reste beaucoup moins. Il n'y a pas une
distance commune à minimiser, mais une par personne.

Cela casse aussi l'algorithme de Weiszfeld. Il marche parce que la somme des distances est une
[fonction convexe](https://fr.wikipedia.org/wiki/Fonction_convexe) : un seul minimum local, et chaque pas descend vers ce
fond. Un temps de trajet en transports en commun n'a pas cette forme : il fait un creux autour de chaque station de
métro et saute d'un coup quand on passe d'un côté à l'autre d'un pont. En descendant la pente, on finit dans le premier
creux venu, pas forcément le minimum global.

Essayons quand même. Francis part de Ramonville, Sébastien de Montaudran, Paulette de Balma. On calcule leur médiane
géométrique et on prend le bar le plus proche : le PK, à Montaudran. Sur ce triangle, la médiane tombe pile sur
Sébastien : quand un angle du triangle dépasse 120°, le point de Fermat est ce sommet-là. Le bar le plus proche est
donc parfait pour Sébastien, beaucoup moins pour Paulette. Score : 37 min à vélo, alors que le meilleur bar (Le Trio,
avenue Jean Chaubet) fait 30 min ; 39 min en transports en commun, contre 28 min pour le meilleur (Dream O'Clock, allées
Jean Jaurès). Et le bar proposé est le même quel que soit le mode : la géométrie ne sait pas que Sébastien a un
métro à côté de chez lui.

![La médiane géométrique](../assets/img/comment-ca-marche/kesako-weber.webp)

Sur 30 groupes tirés au hasard (la comparaison à la fin), ce bar est en médiane 2 min moins bon que le meilleur à
vélo, et 5,5 min en transports en commun, jusqu'à 30 min de différence pour le pire groupe.

## Changer de question : choisir parmi les bars

Puisqu'on ne sait pas trouver le meilleur point de la ville, on change de question : on cherche le meilleur **bar**.
L'espace des solutions passe de toutes les coordonnées de l'agglomération (un espace continu) à une liste finie : les
316 bars, pubs et brasseries en plein air qu'OpenStreetMap connaît dans la zone Tisséo.

L'algorithme naïf devient alors très simple :

1. pour chaque bar, calculer le temps de trajet de chaque participant, avec chacun de ses modes ;
2. en déduire le score de chaque bar ;
3. garder les meilleurs.

Reste à obtenir ces temps. Au départ, l'outil tournait entièrement dans le navigateur et utilisait des services publics :

- [openrouteservice](https://openrouteservice.org/) pour la marche, le vélo et la voiture, d'après le réseau routier
  d'OpenStreetMap. Un seul appel donne une matrice de temps (tous les participants vers tous les candidats), mais le
  quota gratuit est de 50 matrices par jour, partagé par tous les visiteurs du site ;
- [Transitous](https://transitous.org/) pour les transports en commun, un service communautaire gratuit construit
  sur le moteur de calcul d'itinéraires MOTIS. Il calcule un trajet à la fois, environ 1,4 s par trajet ;
- plus tard, en option, l'[API de Tisséo](https://data.toulouse-metropole.fr/) : bien plus rapide (une vingtaine de
  trajets en 2 s), mais elle demande une clé et ne couvre que le réseau Tisséo : ni les trains régionaux
  (TER), ni les cars du département (liO).

La méthode naïve ne tiendrait pas la route : 316 bars × 3 participants, c'est près de 950 trajets en transports en
commun, soit une vingtaine de minutes avec Transitous, ou quelques minutes avec Tisséo sur un quota qu'on ne maitrise
pas. Personne n'attend vingt minutes pour savoir où boire un verre.

## Première solution : chercher autour du barycentre

À défaut d'être exacte, la géométrie donne une idée de la zone où chercher. La première version de l'outil prenait le
barycentre des points de départ et n'évaluait que 8 bars autour.
Huit, parce qu'il faut un trajet par participant et par bar : 24 trajets pour trois personnes, une demi-minute avec
Transitous.

Quels 8 bars ? Les plus proches du barycentre, c'est tentant mais mauvais : les bars vont généralement par grappes, autour d'une
place ou le long d'une rue. Place de la Trinité, il y en a douze à quelques pas les uns des autres.

![Place de la Trinité](../assets/img/comment-ca-marche/kesako-trinite.webp)

Les 8 plus proches sont donc souvent dans la même grappe, avec des temps presque identiques : on paie 24 trajets pour la même information, et
les trois propositions finales sont trois bars voisins. Mesuré : avec cette règle, deux des trois propositions étaient
à moins de 300 m l'une de l'autre dans les deux tiers des cas.

On impose donc un écart : on prend les bars du plus proche au plus loin, en sautant ceux qui sont à moins de 700 m d'un
bar déjà choisi, et on élargit le cercle de recherche (1 km au départ, puis 500 m de plus à chaque fois) jusqu'à en
avoir 8.

|                                    |                                    |
| ---------------------------------- | ---------------------------------- |
| ![](../assets/img/comment-ca-marche/kesako-barycentre-0.webp) | ![](../assets/img/comment-ca-marche/kesako-barycentre-1.webp) |
| ![](../assets/img/comment-ca-marche/kesako-barycentre-2.webp) | ![](../assets/img/comment-ca-marche/kesako-barycentre-3.webp) |

![Les 8 bars](../assets/img/comment-ca-marche/kesako-barycentre-8.webp)

Cette méthode ne garantit rien, mais elle trouve vite un lieu raisonnable, sans service propriétaire. Elle a surtout un
défaut de fond : **elle ignore les modes de transport**. Le barycentre est le même que tout le monde marche ou que
tout le monde prenne le métro. Sur les 30 groupes, quand tout le monde est à vélo, le meilleur des 8 bars est en médiane le
meilleur bar de la ville, et au pire à 1 min. En transports en commun, l'écart est de 0,5 min en médiane, mais monte
jusqu'à 13 min. Le meilleur bar est alors souvent en dehors du cercle, près d'une station de métro : pour nos trois
amis, 39 min pour le meilleur des 8, contre 28 min pour Dream O'Clock, à Jean Jaurès.

Pondérer chacun par la vitesse de son mode (la médiane géométrique pondérée) a été essayé : c'est pire. La médiane
minimise une somme, donc elle se désintéresse de celui qui vient de loin, justement celui que notre score protège.

## Changer d'échelle : un serveur à la maison

Le vrai verrou, ce sont les services de calcul : lents, limités en nombre d'appels, et chacun calcule un trajet à la
fois. Or [MOTIS](https://github.com/motis-project/motis), le moteur derrière Transitous, est un logiciel libre qu'on
peut faire tourner soi-même, avec les horaires de Tisséo (publiés au format
[GTFS](https://fr.wikipedia.org/wiki/General_Transit_Feed_Specification)) et la carte d'OpenStreetMap. Il calcule aussi
les temps à pied, à vélo et en voiture, ce qui remplace totalement openrouteservice.

Le service public de Transitous tourne sur des machines prêtées par des bénévoles, et la puissance de calcul ne pousse
pas dans les arbres (n'en déplaise à [Sam Altman](https://www.ign.com/articles/openai-ceo-sam-altman-thinks-its-terrible-for-you-to-have-ram-in-your-gaming-pc)).
La solution : investir dans un petit serveur à la maison, avec notre propre instance de MOTIS. 300 € pour un mini-PC reconditionné (6
cœurs, 16 Go de mémoire, 512 Go de disque), branché derrière la box.

Plus de quota, plus d'aller-retour sur internet pour chaque trajet. La page envoie une seule question au serveur (les
positions, les modes, l'heure), et le serveur renvoie les propositions.

Peut-on enfin tout calculer ? Oui. À vélo, c'est même facile : MOTIS donne d'un coup les temps exacts d'une
personne vers tous les bars, 0,3 s pour trois personnes. En transports en commun, il faut un calcul par personne et par
bar, soit près de 950 trajets pour trois personnes : 9,5 s sur ce serveur, 6 calculs à la fois. C'est la force
brute : elle donne à coup sûr le meilleur bar. Mais c'est encore trop long pour un outil qu'on veut ressenti comme instantané, et ça
ne passe pas à l'échelle : pour les 1 450 restaurants, ou une ville plus grande, le temps grandit avec le nombre de
lieux.

## Estimer tout, calculer exactement peu

MOTIS peut en fait répondre à deux questions différentes.

**Le calcul exact** : « pour être à ce bar à 19h10 au plus tard, quel est le meilleur trajet ? ». MOTIS cherche le
trajet complet : quelle ligne, quel arrêt, quelle correspondance, et le tracé à dessiner sur la carte. Il faut un
calcul par personne et par bar, environ 20 ms chacun.

**L'estimation** : « en partant de chez moi à 18h, à quelle heure j'arrive à chacun des bars ? ». MOTIS explore le
réseau une seule fois depuis le point de départ (avec l'algorithme RAPTOR, une passe par correspondance supplémentaire)
et lit l'heure d'arrivée à toutes les destinations d'un coup. Un seul calcul par personne, quel que soit le nombre de
bars. Mais ça ne répond pas tout à fait à la question posée (on veut arriver pour 19h, pas partir à 18h), et le temps
obtenu est souvent trop long de quelques minutes, parfois de plus de 10. Assez bon pour trier, pas pour classer.

![Coût de l'estimation selon le nombre de bars](../assets/img/comment-ca-marche/kesako-cout-estimation.webp)

Une estimation vers les 316 bars prend 1,2 s, contre 14 ms vers un seul : c'est plus long, mais 3,5 fois moins que
316 estimations séparées. Chaque bar ajoute environ 4 ms, mais l'exploration du réseau n'est faite qu'une fois.

D'où une méthode hiérarchique, du grossier au fin :

1. **estimer** le temps de chacun vers tous les candidats (une recherche par personne) ;
2. garder les 20 meilleurs selon cette estimation, et **calculer exactement** les temps vers eux seulement ;
3. classer avec les temps exacts, et proposer les 3 meilleurs.

Pour trois personnes et les bars, l'estimation prend une demi-seconde et les calculs exacts un quart de seconde. Et le
résultat ne perd presque rien face à la force brute (voir la comparaison).

## Regrouper les bars en zones

Dernière astuce pour accélérer le calcul. On l'a vu, deux bars à 50 m l'un de l'autre sont presque équivalents pour le groupe. Alors
pourquoi les évaluer tous les deux ? On regroupe les bars proches en **zones**, et on n'estime que le temps vers un bar
de chaque zone, son **représentant**.

### Fabriquer les zones

Les zones sont calculées une fois pour toutes, à partir des données d'OpenStreetMap :

1. on mesure le temps à pied (avec MOTIS) entre chaque bar et ses voisins à moins de 400 m à vol d'oiseau. Au-delà, il
   faudrait plus de 5 min de marche de toute façon ;
2. au départ, chaque bar est seul dans son groupe ;
3. pour deux groupes, on regarde la plus longue marche entre un bar de l'un et un bar de l'autre. On fusionne les deux
   groupes pour lesquels elle est la plus courte, à condition qu'elle reste sous 5 min ;
4. on recommence jusqu'à ce qu'aucune fusion ne soit possible.

C'est le [regroupement hiérarchique à lien complet](https://en.wikipedia.org/wiki/Complete-linkage_clustering), avec le
temps de marche comme distance. Le « lien complet » garantit qu'aucune zone ne fait plus de 5 min à pied d'un bout à
l'autre. La variante plus naïve, qui relie de proche en proche les bars à moins de X mètres, s'emballe : à 250 m, elle
fabriquait une « zone » de 115 bars étalée sur 2,3 km.

|                                         |                                           |
| --------------------------------------- | ----------------------------------------- |
| ![](../assets/img/comment-ca-marche/zones-etapes-00-depart.webp)   | ![](../assets/img/comment-ca-marche/zones-etapes-01a-possibles.webp) |
| ![](../assets/img/comment-ca-marche/zones-etapes-01b-fusions.webp) | ![](../assets/img/comment-ca-marche/zones-etapes-02b-fusions.webp)   |
| ![](../assets/img/comment-ca-marche/zones-etapes-03b-fusions.webp) | ![](../assets/img/comment-ca-marche/zones-etapes-06-zones.webp)      |

*16 bars entre Compans et Arnaud-Bernard. Une arête relie deux groupes qui peuvent fusionner ; à la fin, la fusion la
moins longue dépasserait 5 min, elle est refusée.*

Le représentant d'une zone est le bar le plus proche de son centre. Comme les zones apparaissent dans les résultats,
elles ont un nom, choisi automatiquement :

- un bar seul donne son nom à sa zone ;
- sinon, la zone prend le nom de l'arrêt de métro ou de bus le plus proche de son représentant ;
- si plusieurs zones tombent sur le même arrêt, la plus proche garde son nom ; les autres prennent le nom de leur rue la
  plus représentée qui n'est pas déjà prise.

Pour Toulouse, les 316 bars forment 161 zones. La plus grande, place de la Trinité, compte 12 bars ; 104 bars restent
seuls dans leur zone.

![zones_distribution](../assets/img/comment-ca-marche/zones-distribution.webp)

![Les zones du centre-ville](../assets/img/comment-ca-marche/kesako-zones-centre.webp)

Un bar seul n'est pas forcément perdu en pleine campagne : la marche compte, pas la distance. La péniche du Cri de la
Mouette, à 73 m d'un café mais à 9 min à pied, n'a personne dans sa zone.

### Se servir des zones

La méthode hiérarchique devient :

1. **estimer** les temps vers le représentant de chaque zone (161 au lieu de 316 bars) ;
2. **calculer exactement** les temps vers les représentants des 20 meilleures zones ;
3. garder les 3 meilleures zones à au moins 500 m les unes des autres ;
4. dans chacune, **calculer exactement** les temps vers au plus 5 bars, et proposer le meilleur de chaque zone.

Pour Francis, Sébastien et Paulette en transports en commun :

|                                   |                                   |
| --------------------------------- | --------------------------------- |
| ![](../assets/img/comment-ca-marche/kesako-entonnoir-1.webp) | ![](../assets/img/comment-ca-marche/kesako-entonnoir-2.webp) |
| ![](../assets/img/comment-ca-marche/kesako-entonnoir-3.webp) | ![](../assets/img/comment-ca-marche/kesako-entonnoir-4.webp) |

Au total, 3 estimations et 78 trajets exacts au lieu de 950, et le meilleur bar de la ville en tête : Dream O'Clock,
28 min.

Pourquoi au moins 500 m entre les zones ? Sans cette règle, les trois meilleurs bars sont en médiane à 96 m les uns des
autres, et deux d'entre eux sont dans la même zone dans 25 cas sur 30. Proposer trois bars de la même place, ce n'est
pas proposer trois choix vraiment différents.

Pourquoi 5 bars au plus par zone, et lesquels ? Dans une grande zone, les bars les plus proches du représentant
donneraient à peu près les mêmes temps que lui. On les choisit donc
[le plus loin possible les uns des autres](https://en.wikipedia.org/wiki/Farthest-first_traversal) : à chaque fois, le
bar le plus éloigné de ceux déjà choisis. C'est là, pas autour du barycentre, que cette règle a fait ses preuves. Les
autres bars de la zone restent proposés, et leurs temps sont calculés si on clique dessus. C'est la même logique que pour l'étape précédente, mais à un niveau en dessous.

Les bars d'une même zone sont-ils vraiment équivalents ? Mesuré sur les 30 groupes, en regardant pour chaque zone le
bar le plus éloigné du représentant en score : à vélo, l'écart est de 0,4 min en médiane (1 min pour 9 zones sur 10) ;
en transports en commun, 1 min en médiane, 3 min pour 9 zones sur 10, et jusqu'à 14 min. Souvent oui, donc, pas
toujours en transports en commun : un bar à 3 min de marche de plus peut faire rater une correspondance. C'est pour ça
qu'on ne s'arrête pas au représentant et qu'on calcule aussi des bars à l'intérieur des zones retenues.

Les résultats montrent le meilleur bar et sa zone, qui parle souvent autant que le bar (« place de la Trinité ») et
laisse au groupe le choix sur place.

Ce que les zones apportent, c'est donc surtout un gain de temps et de pertinence des résultats proposés, mais elles ne trouvent pas un meilleur bar que l'algorithme sans zones. Elles
divisent par deux le travail de l'estimation, la partie la plus lente, et réduisent les calculs exacts dans les cas
difficiles. Et elles donnent à la réponse la forme qu'on voulait : des quartiers où on a le choix, plutôt qu'une adresse
unique.

Comme on n'évalue pas tous les bars, rien ne garantit mathématiquement que le meilleur soit parmi les trois proposés.
Reste à mesurer à quel point on s'en éloigne.

# Comparer les méthodes

On compare les méthodes sur deux critères :

- **le temps de réponse**, entre le clic et l'affichage des propositions : c'est ce qui rend l'outil agréable ou
  pénible ;
- **l'écart au meilleur bar** : la différence de score entre le bar proposé en premier et le meilleur bar de toute la
  ville, en minutes et en pourcentage.

Pour connaître le meilleur bar, on fait tourner MOTIS sur un PC et on calcule, avec un peu de patience, les temps
exacts de chaque participant vers chacun des 316 bars. Cet « oracle » sert de référence.

Les groupes de test : 30 groupes de trois personnes tirés au hasard dans l'agglomération, une fois tous à vélo, une
fois tous en transports en commun, un mardi à 19h. Les méthodes comparées :

1. le bar le plus proche de la médiane géométrique (Weiszfeld) ;
2. le barycentre et 8 bars espacés de 700 m (la première version de l'outil) ;
3. la force brute, tous les bars en exact ;
4. la méthode hiérarchique avec les zones (l'outil aujourd'hui).

![Écart au meilleur bar](../assets/img/comment-ca-marche/kesako-comparaison-ecarts.webp)

Attention, l'échelle des temps est logarithmique : chaque graduation vaut dix fois la précédente, et une barre
à peine plus haute qu'une autre peut cacher un calcul dix fois plus long.

![Temps de calcul](../assets/img/comment-ca-marche/kesako-comparaison-temps.webp)

Ce qu'on en retient :

- **la médiane géométrique** est la plus rapide (un seul bar à calculer) et de loin la moins bonne : 2 min de trop en
  médiane à vélo, 5,5 min en transports en commun, jusqu'à 30 min. Elle ne regarde ni les modes, ni le réseau, ni le
  plus long trajet ;
- **le barycentre et ses 8 bars** s'en sortent très bien à vélo, où la géométrie dit à peu près la vérité. En
  transports en commun, c'est bien en médiane (0,5 min) mais parfois raté de 13 min. Et sa rapidité ici est trompeuse :
  sur notre MOTIS, 0,24 s ; avec les services qu'il utilisait vraiment, mesurés le même jour sur 3 groupes, 69 s avec
  Transitous et 3 s avec l'API Tisséo ;
- **la force brute** est parfaite par définition, et rapide à vélo. En transports en commun, 9,5 s ;
- **la méthode hiérarchique avec les zones** trouve le meilleur bar de la ville dans 28 groupes sur 30 en transports en commun (au
  pire 1,5 min de trop), et 26 sur 30 à vélo (au pire 0,2 min), en moins d'une seconde. Sur le serveur, qui a moins de
  cœurs que le PC des mesures, c'est 1,2 s en médiane pour des bars.

Bref, on garde presque toute la qualité de la force brute pour un dixième de son temps. Ce qui reste à gagner se joue
maintenant sur la vitesse, pas sur la qualité.

Une précision sur l'honnêteté de la comparaison : la médiane géométrique ne calcule qu'un bar, le barycentre 8, et il
garde le meilleur des 8. Les mesures portent sur des bars, un mardi à 19h, et sur des groupes dont les points de
départ sont tirés parmi les lieux d'OpenStreetMap, donc plus souvent en ville qu'en grande périphérie.

# À côté : pourquoi donner une heure de rendez-vous ?

À pied ou à vélo, le temps de trajet ne dépend presque pas de l'heure. En transports en commun, si : le métro A passe
toutes les 2 min vers 17h, toutes les 7 min à 21h et toutes les 8 min après 23h, et certains bus pas du tout le soir. En voiture aussi, à cause des
bouchons… mais notre modèle les ignore : il roule à la vitesse limite, à toute heure. Une piste d'amélioration à part
entière.

Pourquoi une heure ronde, au quart d'heure, et pas 19h23 ? D'abord parce qu'on ne se donne pas rendez-vous à 19h23
(sauf si on est le genre de personne à écorcher des chats). Ensuite parce que les horaires créent des effets de bord. Pour un rendez-vous à 19h
pile, le bus qui arrive à 19h01 ne compte pas, il faut prendre celui d'avant. D'Aeroscopia, à Beauzelle, au Brennans' Snug, à
Seilh : le bus 71 qui part à 18h48 arrive à 19h04, 16 min de trajet. Pour être là à 19h pile, il faut celui de 18h18,
qui arrive à 18h37 : 42 min, dont 23 à attendre devant le bar.

On accepte donc **jusqu'à 10 min de retard** : un trajet qui arrive entre 19h et 19h10 est valable. Arriver en avance
est permis aussi, mais l'attente jusqu'à 19h compte dans le temps de trajet (sinon un bus qui arrive à 18h15 aurait
l'air aussi bon qu'un bus qui arrive à 18h55). Mesuré : entre 5 et 15 min de tolérance, les propositions changent peu.
À 0 min, le premier bar proposé change dans quatre cas sur cinq.

# Pistes d'amélioration

On peut toujours faire mieux, le diable se cache dans les détails.

- **Un moteur fait maison.** MOTIS n'est pas fait pour notre calcul : chaque estimation repart de zéro, sans réutiliser
  ce qui a déjà été calculé. Il fait aussi bien plus que ce dont on a besoin (recherche d'adresses, tuiles de carte,
  calcul sur carte graphique…). Un moteur de transports en commun écrit pour ce seul usage, par exemple en Rust (pour
  l'intérêt pédagogique, plus que pour la vitesse : MOTIS est déjà en C++), serait plus léger et pourrait évaluer chaque
  bar exactement.
- **Calculer pendant qu'on remplit le formulaire.** Plutôt que d'attendre le clic, envoyer chaque position dès qu'elle
  est saisie : l'estimation, la partie la plus longue, serait prête avant le clic. Pour des bars, elle pèse
à peu près la moitié du calcul.
- **La voiture aux heures de pointe**, avec des temps qui dépendent de l'heure.
